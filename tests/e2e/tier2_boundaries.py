"""Tier 2: Boundary, corner-case, malformed-input, and negative security tests across Areas A–E."""

from __future__ import annotations

import glob
import json
import re
import shutil
import subprocess
import tempfile
import tomllib
import xml.etree.ElementTree as ET
from pathlib import Path

from helpers import (
    ENGINE_PLATFORMS,
    LauncherSandbox,
    MockOpenAiServer,
    NEW_6_NON_LATIN_SCRIPTS,
    OMARCHY_50_LOCALES,
    PAPERCRAFT_PALETTES,
    QT_50_LOCALES,
    REPO_ROOT,
    assert_glassy_doc_structure,
    base_isolated_env,
    canonical_svg_xml,
    detect_lavapipe_icd,
    e2e_test,
    extract_install_cp_sources,
    extract_js_function,
    extract_pkgbuild_function,
    extract_workflow_uses,
    find_lrelease,
    install_agent_spy,
    install_curl_spy,
    local_model_entry,
    make_openai_chat_response,
    make_synthetic_png,
    make_synthetic_ppm,
    parse_workflow_jobs,
    read_jsonl,
    remote_model_entry,
    render_papercraft_svg,
    run_cargo_test_filter,
    run_engine_json,
    strip_markdown_fenced_blocks,
    strip_rust_comments,
    validate_notification_argv,
    validate_plugin_dir,
    write_network_json,
    write_secret_file,
    write_status_json,
)

# ===========================================================================
# AREA A — Hardware, Memory, Vulkan/DMA-BUF, GPU & ML/NPU Boundaries (7 tests)
# ===========================================================================


@e2e_test(
    tier=2,
    area="A",
    features=("F4",),
    desc="OMASTUDIO_GPU=0 and OMASTUDIO_GPU=cpu cleanly disable GPU without crashing",
)
def t2_a01_gpu_off_aliases_0_and_cpu() -> None:
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        for val in ("0", "cpu", "CPU", "off"):
            env = base_isolated_env(Path(td), extra={"OMASTUDIO_GPU": val})
            payload, _ = run_engine_json(["gpu"], env=env)
            assert payload["success"] is True, f"gpu failed for OMASTUDIO_GPU={val}: {payload}"
            data = payload["data"]
            assert data.get("enabled") is False, (
                f"Expected enabled=False for OMASTUDIO_GPU={val}: {data}"
            )
            reason = data.get("reason") or ""
            assert "OMASTUDIO_GPU" in reason, (
                f"Expected OMASTUDIO_GPU disable reason for OMASTUDIO_GPU={val}, got {reason!r}"
            )
            assert data.get("platform") in ENGINE_PLATFORMS, (
                f"gpu.data.platform missing/invalid for OMASTUDIO_GPU={val}: {data}"
            )
            assert isinstance(data.get("unified_memory"), bool), (
                f"gpu.data.unified_memory must be bool: {data}"
            )
            assert data.get("vram_cap_mib") in {96, 160}, (
                f"gpu.data.vram_cap_mib expected 96 or 160, got {data.get('vram_cap_mib')!r}"
            )


@e2e_test(
    tier=2,
    area="A",
    features=("F3", "F4"),
    desc="Invalid OMASTUDIO_GPU_DEVICE index/substring and nonexistent VK_DRIVER_FILES never crash engine",
)
def t2_a02_gpu_invalid_device_and_missing_vk_icd_no_crash() -> None:
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        root = Path(td)
        for label, extra in (
            ("out-of-range index", {"OMASTUDIO_GPU_DEVICE": "99", "OMASTUDIO_GPU": "software"}),
            (
                "bogus substring",
                {"OMASTUDIO_GPU_DEVICE": "NonExistentAdapterXYZ999", "OMASTUDIO_GPU": "software"},
            ),
            (
                "missing VK_DRIVER_FILES",
                {"VK_DRIVER_FILES": str(root / "does_not_exist.json"), "OMASTUDIO_GPU": "software"},
            ),
        ):
            env = base_isolated_env(root / "home", extra=extra)
            payload, _ = run_engine_json(["gpu"], env=env)
            assert payload["success"] is True, f"gpu crashed/errored on {label}: {payload}"
            data = payload["data"]
            assert isinstance(data.get("enabled"), bool), (
                f"gpu.data.enabled must be bool for {label}: {data}"
            )
            assert data.get("platform") in ENGINE_PLATFORMS, (
                f"gpu.data.platform missing/invalid for {label}: {data}"
            )
            vram = data.get("vram_cap_mib")
            assert isinstance(vram, int) and not isinstance(vram, bool) and vram in {96, 160}, (
                f"gpu.data.vram_cap_mib invalid for {label}: {vram!r}"
            )
            if "DEVICE" in str(extra):
                assert data["enabled"] is False, (
                    f"Expected enabled=False for {label}: {data}"
                )


@e2e_test(
    tier=2,
    area="A",
    features=("F5",),
    desc="Corrupt ORT_DYLIB_PATH fails gracefully in npu command (available=false, rc=0)",
)
def t2_a03_npu_corrupt_ort_dylib_graceful_fallback() -> None:
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        root = Path(td)
        bad_so = root / "libonnxruntime.so"
        bad_so.write_bytes(b"NOT_AN_ELF_BINARY_CORRUPT_HEADER")
        env = base_isolated_env(root / "home", extra={"ORT_DYLIB_PATH": str(bad_so)})
        payload, _ = run_engine_json(["npu"], env=env)
        assert payload["success"] is True, f"npu failed on corrupt ORT_DYLIB_PATH: {payload}"
        data = payload["data"]
        assert data.get("available") is False, f"Corrupt ORT_DYLIB_PATH unexpectedly available: {data}"
        reason = data.get("reason") or ""
        assert str(bad_so) in reason and (
            "cannot initialize" in reason.lower() or "dlopen" in reason.lower() or "cannot load" in reason.lower()
        ), f"npu reason did not prove corrupt ORT_DYLIB_PATH ({bad_so}) load failure: {reason!r}"
        assert data.get("platform") in ENGINE_PLATFORMS, f"npu.data.platform missing/invalid: {data}"
        assert isinstance(data.get("hints"), list), f"npu.data.hints must be a list: {data}"


@e2e_test(
    tier=2,
    area="A",
    features=("F2",),
    desc="src/hw.rs enforces fail-closed contradictions, non-UEFI qcom -> aarch64, and N1X BIOS 0.x flag",
)
def t2_a04_hw_contradictions_qualcomm_no_efi_and_n1x_bios_0x() -> None:
    hw_rs = REPO_ROOT / "src" / "hw.rs"
    assert hw_rs.is_file(), "src/hw.rs missing"
    src = hw_rs.read_text(encoding="utf-8")

    # Verify fail-closed contradiction detection, UEFI gate, and BIOS 0.x gate exist
    assert "firmware/efi" in src, "src/hw.rs must enforce /sys/firmware/efi gate for aarch64-qualcomm"
    assert "bios_version" in src and "n1x_legacy_bios" in src, (
        "src/hw.rs must inspect /sys/class/dmi/id/bios_version for N1X 0.x BIOS"
    )
    assert re.search(r"contradict", src, re.IGNORECASE), (
        "src/hw.rs must implement fail-closed contradiction detection"
    )
    assert "device-tree/compatible" in src and "devicetree/base/compatible" in src, (
        "src/hw.rs must cross-check both /proc/device-tree/compatible and /sys/firmware/devicetree/base/compatible"
    )

    run_cargo_test_filter("hw::", min_passed=5)


@e2e_test(
    tier=2,
    area="A",
    features=("F2", "F4"),
    desc="Exact 9437184 KiB low_memory boundary tightens preview_vram_cap (160->96 MiB) and evict (10->4s)",
)
def t2_a05_memory_9437184_kib_exact_boundary_and_vram_cap() -> None:
    hw_rs = REPO_ROOT / "src" / "hw.rs"
    assert hw_rs.is_file(), "src/hw.rs missing"
    hw_src = hw_rs.read_text(encoding="utf-8")
    assert "9_437_184" in hw_src or "9437184" in hw_src, (
        "src/hw.rs must use exact upstream low_memory threshold 9437184 KiB (9216 MiB)"
    )

    gpu_mod = (REPO_ROOT / "src" / "gpu" / "mod.rs").read_text(encoding="utf-8")
    assert "96" in gpu_mod and ("preview_vram_cap" in gpu_mod or "vram_cap_mib" in gpu_mod), (
        "src/gpu/mod.rs must dynamically tighten VRAM cap to 96 MiB on low_memory hosts"
    )
    assert "oversized_idle_evict" in gpu_mod or "from_secs(4)" in gpu_mod, (
        "src/gpu/mod.rs must tighten idle eviction to 4s on low_memory hosts"
    )

    run_cargo_test_filter("hw::", min_passed=5)
    lvp = detect_lavapipe_icd()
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
    tier=2,
    area="A",
    features=("F3",),
    desc="dmabuf_enabled_by_env rejects OMASTUDIO_GPU=off|0|cpu and OMASTUDIO_PREVIEW_MODE=shm; missing Vulkan ext falls back",
)
def t2_a06_vulkan_missing_extension_and_dmabuf_env_guards() -> None:
    shm_src = (REPO_ROOT / "src" / "preview_shm.rs").read_text(encoding="utf-8")
    assert "OMASTUDIO_GPU" in shm_src, (
        "src/preview_shm.rs::dmabuf_enabled_by_env() must disable DMA-BUF when OMASTUDIO_GPU=off|0|cpu"
    )
    assert "OMASTUDIO_PREVIEW_MODE" in shm_src, (
        "src/preview_shm.rs::dmabuf_enabled_by_env() must honor OMASTUDIO_PREVIEW_MODE"
    )

    run_cargo_test_filter("preview_shm::", min_passed=1)
    run_cargo_test_filter("viewport_rhi::", min_passed=1)


@e2e_test(
    tier=2,
    area="A",
    features=("F5",),
    desc="ml.rs QNN detection skips QNN when /dev/fastrpc-* exists without libQnnHtp.so",
)
def t2_a07_ml_qnn_missing_libqnnhtp_skips_qnn() -> None:
    ml_src = (REPO_ROOT / "src" / "ml.rs").read_text(encoding="utf-8")
    assert "qnn_backend_path" in ml_src or "libQnnHtp.so" in ml_src, (
        "src/ml.rs must verify libQnnHtp.so presence before enabling QNN EP"
    )
    assert "qcom-firmware-extract" in ml_src or "hints" in ml_src, (
        "src/ml.rs must populate platform/accelerator hints"
    )
    run_cargo_test_filter("ml::", min_passed=4)


# ===========================================================================
# AREA B — Local AI & Multi-Account Negative / Security Boundaries (9 tests)
# ===========================================================================


@e2e_test(
    tier=2,
    area="B",
    features=("F11",),
    desc="O_NOFOLLOW rejects symlinked status.json, network.json, agent-local/key, and remotes/<host>.key (with regular-file positive controls)",
)
def t2_b01_omarchy_local_rejects_symlink_status_network_and_keys() -> None:
    valid_local = "VALID_LOCAL_KEY_CTRL_111"
    valid_remote = "VALID_SPARK_KEY_CTRL_222"
    local_canary = "SYMLINK_LOCAL_SECRET_MUST_NEVER_BE_READ_999"
    remote_canary = "SYMLINK_REMOTE_SECRET_MUST_NEVER_BE_READ_888"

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

        state_dir = xdg_state / "omarchy" / "agent-local"
        state_dir.mkdir(parents=True)
        key_dir = xdg_config / "omarchy" / "agent-local"
        key_dir.mkdir(parents=True)
        remotes_dir = key_dir / "remotes"
        remotes_dir.mkdir(parents=True)

        env = base_isolated_env(
            home,
            xdg_config=xdg_config,
            xdg_state=xdg_state,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin"},
        )

        # Phase 0 (Local Positive Control): regular status.json + regular agent-local/key must succeed
        status_path = write_status_json(
            xdg_state,
            {"qwen3": local_model_entry("qwen3", srv.v1_url, port=srv.port, kind="text")},
            last="qwen3",
        )
        write_secret_file(key_dir / "key", valid_local)
        prov0, _ = run_engine_json(["ai", "providers"], env=env)
        assert prov0["success"] is True, f"Positive local ai providers failed: {prov0}"
        p0 = {p["id"]: p for p in prov0["data"]["providers"]}
        assert "omarchy-local" in p0, f"omarchy-local provider not implemented: {sorted(p0)}"
        assert p0["omarchy-local"]["ready"] is True, (
            f"Local positive control expected ready=True: {p0['omarchy-local']}"
        )
        assert "qwen3" in (p0["omarchy-local"].get("models") or []), (
            f"Local positive control missing qwen3: {p0['omarchy-local']}"
        )
        res_ok, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy-local", "--prompt", "Brighten"],
            env=env,
        )
        assert res_ok["success"] is True, f"Local positive control ai edit failed: {res_ok}"
        assert srv.requests and srv.requests[-1]["headers"].get("authorization") == f"Bearer {valid_local}", (
            f"Local positive control did not send valid local key: {srv.requests[-1] if srv.requests else None}"
        )

        # Case 1: symlinked status.json -> rejected (ready == False, models == [])
        real_status = root / "real_status.json"
        shutil.move(str(status_path), str(real_status))
        status_path.symlink_to(real_status)
        prov1, _ = run_engine_json(["ai", "providers"], env=env)
        p1 = {p["id"]: p for p in prov1["data"]["providers"]}
        assert p1["omarchy-local"]["ready"] is False, (
            "Symlinked status.json was accepted instead of rejected via O_NOFOLLOW!"
        )
        assert p1["omarchy-local"]["models"] == [], (
            f"Symlinked status.json leaked models: {p1['omarchy-local']['models']!r}"
        )

        # Case 2: real status.json + symlinked agent-local/key -> canary key NEVER read/sent
        status_path.unlink()
        shutil.copy2(real_status, status_path)
        (key_dir / "key").unlink()
        real_local_key = root / "real_local_key.txt"
        write_secret_file(real_local_key, local_canary)
        (key_dir / "key").symlink_to(real_local_key)

        prov2, _ = run_engine_json(["ai", "providers"], env=env)
        p2 = {p["id"]: p for p in prov2["data"]["providers"]}
        assert p2["omarchy-local"]["ready"] is True, (
            f"Restored regular status.json should be ready in Case 2: {p2['omarchy-local']}"
        )
        run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy-local", "--prompt", "Brighten"],
            env=env,
        )
        for call in read_jsonl(curl_log):
            assert local_canary not in call["stdin"], "O_NOFOLLOW FAILED: symlinked local key sent in stdin!"
            assert local_canary not in " ".join(call["argv"]), "O_NOFOLLOW FAILED: symlinked local key in argv!"
        for req in srv.requests:
            assert local_canary not in (req["headers"].get("authorization") or ""), (
                "O_NOFOLLOW FAILED: symlinked local key sent in Authorization header!"
            )

        # Case 3: Tailscale positive control (regular network.json + remotes/spark.key), then symlinked network.json
        status_path.unlink()
        remote_ep = "https://spark.tail12345.ts.net/local-ai/qwen-ts/v1"
        net_path = write_network_json(
            xdg_state,
            {"spark/qwen-ts": remote_model_entry("spark", "qwen-ts", remote_ep)},
        )
        write_secret_file(remotes_dir / "spark.key", valid_remote)

        prov3_ok, _ = run_engine_json(["ai", "providers"], env=env)
        p3_ok = {p["id"]: p for p in prov3_ok["data"]["providers"]}
        assert p3_ok["omarchy-local"]["ready"] is True, (
            f"Tailscale positive control expected ready=True: {p3_ok['omarchy-local']}"
        )
        assert "spark/qwen-ts" in (p3_ok["omarchy-local"].get("models") or []), (
            f"Tailscale positive control missing spark/qwen-ts: {p3_ok['omarchy-local']}"
        )
        res_r_ok, _ = run_engine_json(
            [
                "ai", "edit", str(photo),
                "--provider", "omarchy-local", "--model", "spark/qwen-ts", "--prompt", "Brighten",
            ],
            env=env,
        )
        assert res_r_ok["success"] is True, f"Tailscale positive control ai edit failed: {res_r_ok}"
        assert srv.requests[-1]["headers"].get("authorization") == f"Bearer {valid_remote}", (
            f"Tailscale positive control did not send valid spark.key: {srv.requests[-1]}"
        )

        # Now replace network.json with symlink -> must be rejected
        real_network = root / "real_network.json"
        shutil.move(str(net_path), str(real_network))
        net_path.symlink_to(real_network)
        prov3_sym, _ = run_engine_json(["ai", "providers"], env=env)
        p3_sym = {p["id"]: p for p in prov3_sym["data"]["providers"]}
        assert p3_sym["omarchy-local"]["ready"] is False, (
            "Symlinked network.json was accepted instead of rejected via O_NOFOLLOW!"
        )
        assert "spark/qwen-ts" not in (p3_sym["omarchy-local"].get("models") or []), (
            f"Symlinked network.json leaked remote model: {p3_sym['omarchy-local']['models']!r}"
        )

        # Case 4: real network.json + symlinked remotes/spark.key -> canary remote key NEVER read/sent
        net_path.unlink()
        shutil.copy2(real_network, net_path)
        (remotes_dir / "spark.key").unlink()
        real_remote_key = root / "real_remote_key.txt"
        write_secret_file(real_remote_key, remote_canary)
        (remotes_dir / "spark.key").symlink_to(real_remote_key)

        run_engine_json(
            [
                "ai", "edit", str(photo),
                "--provider", "omarchy-local", "--model", "spark/qwen-ts", "--prompt", "Brighten",
            ],
            env=env,
        )
        for call in read_jsonl(curl_log):
            assert remote_canary not in call["stdin"], (
                "O_NOFOLLOW FAILED: symlinked remotes/spark.key sent in stdin!"
            )
            assert remote_canary not in " ".join(call["argv"]), (
                "O_NOFOLLOW FAILED: symlinked remotes/spark.key in argv!"
            )
        for req in srv.requests:
            assert remote_canary not in (req["headers"].get("authorization") or ""), (
                "O_NOFOLLOW FAILED: symlinked remotes/spark.key sent in Authorization header!"
            )


@e2e_test(
    tier=2,
    area="B",
    features=("F11",),
    desc="Oversized status.json/network.json (>256 KiB) and oversized agent-local/key & remotes/<host>.key (>512 B) are rejected safely",
)
def t2_b02_omarchy_local_rejects_oversized_files() -> None:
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

        state_dir = xdg_state / "omarchy" / "agent-local"
        state_dir.mkdir(parents=True)
        env = base_isolated_env(
            home,
            xdg_config=xdg_config,
            xdg_state=xdg_state,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin"},
        )

        # Case 1: Oversized status.json (>256 KiB) rejected + positive normal status.json accepted
        base_doc = json.dumps({
            "models": {"qwen3": local_model_entry("qwen3", srv.v1_url, port=srv.port)},
            "last": "qwen3",
        })
        status_path = state_dir / "status.json"
        status_path.write_text(base_doc + (" " * (300 * 1024)), encoding="utf-8")
        prov_big, _ = run_engine_json(["ai", "providers"], env=env)
        p_big = {p["id"]: p for p in prov_big["data"]["providers"]}
        assert "omarchy-local" in p_big, f"omarchy-local provider not implemented: {sorted(p_big)}"
        assert p_big["omarchy-local"]["ready"] is False, (
            "Oversized (>256 KiB) status.json was accepted!"
        )

        status_path.write_text(base_doc, encoding="utf-8")
        prov_ok, _ = run_engine_json(["ai", "providers"], env=env)
        p_ok = {p["id"]: p for p in prov_ok["data"]["providers"]}
        assert p_ok["omarchy-local"]["ready"] is True and "qwen3" in p_ok["omarchy-local"]["models"], (
            f"Positive control normal status.json failed: {p_ok['omarchy-local']}"
        )

        # Case 2: Valid agent-local/key positive control, then oversized (>512 B) local key rejected
        local_key_path = xdg_config / "omarchy" / "agent-local" / "key"
        write_secret_file(local_key_path, "VALID_LOCAL_64B")
        res_ok, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy-local", "--prompt", "Test"],
            env=env,
        )
        assert res_ok["success"] is True, f"Valid local key positive control failed: {res_ok}"
        assert srv.requests[-1]["headers"].get("authorization") == "Bearer VALID_LOCAL_64B", (
            f"Valid local key not sent: {srv.requests[-1]}"
        )

        huge_local_key = "K" * 600
        write_secret_file(local_key_path, huge_local_key)
        run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy-local", "--prompt", "Test"],
            env=env,
        )
        for call in read_jsonl(curl_log):
            assert huge_local_key not in call["stdin"], "Oversized (>512 B) local key was sent in curl stdin!"
            assert huge_local_key not in " ".join(call["argv"]), "Oversized (>512 B) local key in curl argv!"
        for req in srv.requests:
            assert huge_local_key not in (req["headers"].get("authorization") or ""), (
                "Oversized (>512 B) local key appeared in HTTP Authorization!"
            )

        # Case 3: Oversized network.json (>256 KiB) rejected + positive normal network.json accepted
        status_path.unlink()
        remote_ep = "https://spark.tail12345.ts.net/local-ai/qwen-ts/v1"
        net_doc = json.dumps({
            "schema": 1,
            "updated_ms": 1796000000000,
            "tailnet": True,
            "can_share": True,
            "self": "workstation",
            "hosts": {},
            "models": {"spark/qwen-ts": remote_model_entry("spark", "qwen-ts", remote_ep)},
        })
        net_path = state_dir / "network.json"
        net_path.write_text(net_doc + (" " * (300 * 1024)), encoding="utf-8")
        prov_nbig, _ = run_engine_json(["ai", "providers"], env=env)
        p_nbig = {p["id"]: p for p in prov_nbig["data"]["providers"]}
        assert p_nbig["omarchy-local"]["ready"] is False, (
            "Oversized (>256 KiB) network.json was accepted!"
        )
        assert "spark/qwen-ts" not in p_nbig["omarchy-local"]["models"], (
            f"Oversized network.json leaked model: {p_nbig['omarchy-local']}"
        )

        net_path.write_text(net_doc, encoding="utf-8")
        prov_nok, _ = run_engine_json(["ai", "providers"], env=env)
        p_nok = {p["id"]: p for p in prov_nok["data"]["providers"]}
        assert p_nok["omarchy-local"]["ready"] is True and "spark/qwen-ts" in p_nok["omarchy-local"]["models"], (
            f"Positive control normal network.json failed: {p_nok['omarchy-local']}"
        )

        # Case 4: Valid remotes/spark.key positive control, then oversized (>512 B) remote key rejected
        remote_key_path = xdg_config / "omarchy" / "agent-local" / "remotes" / "spark.key"
        write_secret_file(remote_key_path, "VALID_REMOTE_64B")
        res_rok, _ = run_engine_json(
            [
                "ai", "edit", str(photo),
                "--provider", "omarchy-local", "--model", "spark/qwen-ts", "--prompt", "Test",
            ],
            env=env,
        )
        assert res_rok["success"] is True, f"Valid remote key positive control failed: {res_rok}"
        assert srv.requests[-1]["headers"].get("authorization") == "Bearer VALID_REMOTE_64B", (
            f"Valid remote key not sent: {srv.requests[-1]}"
        )

        huge_remote_key = "R" * 600
        write_secret_file(remote_key_path, huge_remote_key)
        run_engine_json(
            [
                "ai", "edit", str(photo),
                "--provider", "omarchy-local", "--model", "spark/qwen-ts", "--prompt", "Test",
            ],
            env=env,
        )
        for call in read_jsonl(curl_log):
            assert huge_remote_key not in call["stdin"], "Oversized (>512 B) remote key was sent in curl stdin!"
            assert huge_remote_key not in " ".join(call["argv"]), "Oversized (>512 B) remote key in curl argv!"
        for req in srv.requests:
            assert huge_remote_key not in (req["headers"].get("authorization") or ""), (
                "Oversized (>512 B) remote key appeared in HTTP Authorization!"
            )


@e2e_test(
    tier=2,
    area="B",
    features=("F11",),
    desc="Malformed/truncated JSON in status.json and network.json fails gracefully without crashing or blocking healthy sibling file",
)
def t2_b03_omarchy_local_malformed_json_does_not_crash() -> None:
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        root = Path(td)
        home = root / "home"
        xdg_state = root / "xdg_state"
        spy_bin = root / "spy_bin"
        install_curl_spy(spy_bin, root / "curl.jsonl")

        state_dir = xdg_state / "omarchy" / "agent-local"
        state_dir.mkdir(parents=True)
        (state_dir / "status.json").write_text('{"models": {"qwen3": { BROKEN TRUNCATED', encoding="utf-8")
        (state_dir / "network.json").write_text("not json at all {{{", encoding="utf-8")

        env = base_isolated_env(
            home, xdg_state=xdg_state, extra={"PATH": f"{spy_bin}:/usr/bin:/bin"}
        )
        # Step 1: Both files corrupted -> graceful ready=False, models=[]
        prov1, _ = run_engine_json(["ai", "providers"], env=env)
        assert prov1["success"] is True, f"ai providers failed on corrupt JSON: {prov1}"
        p1 = {p["id"]: p for p in prov1["data"]["providers"]}
        assert "omarchy-local" in p1, f"omarchy-local provider not implemented: {sorted(p1)}"
        assert p1["omarchy-local"]["ready"] is False, f"Corrupt JSON unexpectedly ready: {p1['omarchy-local']}"
        assert p1["omarchy-local"]["models"] == [], (
            f"Expected empty models on corrupt JSON, got {p1['omarchy-local']['models']!r}"
        )

        # Step 2: Valid status.json + malformed network.json -> local model still discovered
        write_status_json(
            xdg_state,
            {"good-local": local_model_entry("good-local", "http://127.0.0.1:11435/v1", kind="text")},
            last="good-local",
        )
        prov2, _ = run_engine_json(["ai", "providers"], env=env)
        assert prov2["success"] is True, f"ai providers failed in Step 2: {prov2}"
        p2 = {p["id"]: p for p in prov2["data"]["providers"]}
        assert p2["omarchy-local"]["ready"] is True, (
            f"Valid status.json blocked by malformed network.json: {p2['omarchy-local']}"
        )
        assert p2["omarchy-local"]["models"] == ["good-local"], (
            f"Expected ['good-local'] with corrupt network.json, got {p2['omarchy-local']['models']!r}"
        )

        # Step 3: Malformed status.json + valid network.json -> remote model still discovered
        (state_dir / "status.json").write_text('{"models": { CORRUPT', encoding="utf-8")
        write_network_json(
            xdg_state,
            {
                "spark/good-remote": remote_model_entry(
                    "spark", "good-remote", "https://spark.tail.ts.net/local-ai/good-remote/v1"
                )
            },
        )
        prov3, _ = run_engine_json(["ai", "providers"], env=env)
        assert prov3["success"] is True, f"ai providers failed in Step 3: {prov3}"
        p3 = {p["id"]: p for p in prov3["data"]["providers"]}
        assert p3["omarchy-local"]["ready"] is True, (
            f"Valid network.json blocked by malformed status.json: {p3['omarchy-local']}"
        )
        assert p3["omarchy-local"]["models"] == ["spark/good-remote"], (
            f"Expected ['spark/good-remote'] with corrupt status.json, got {p3['omarchy-local']['models']!r}"
        )


@e2e_test(
    tier=2,
    area="B",
    features=("F11",),
    desc="Non-text models (image/video/music), inactive/dead local models, and unpaired/offline remotes are filtered out while valid models survive",
)
def t2_b04_omarchy_local_filters_non_text_inactive_unpaired_offline() -> None:
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        root = Path(td)
        home = root / "home"
        xdg_state = root / "xdg_state"
        spy_bin = root / "spy_bin"
        install_curl_spy(spy_bin, root / "curl.jsonl")

        bad_local = {
            "flux2-klein-4b": local_model_entry(
                "flux2-klein-4b", "http://127.0.0.1:11435/v1", kind="image"
            ),
            "wan-video": local_model_entry(
                "wan-video", "http://127.0.0.1:11436/v1", kind="video"
            ),
            "ace-step": local_model_entry(
                "ace-step", "http://127.0.0.1:11437/v1", kind="music"
            ),
            "stopped-llm": local_model_entry(
                "stopped-llm", "http://127.0.0.1:11438/v1", kind="text", unit="inactive", sub_state="dead"
            ),
            "starting-llm": local_model_entry(
                "starting-llm", "http://127.0.0.1:11439/v1", kind="text", unit="active", sub_state="start-pre"
            ),
        }
        bad_remote = {
            "spark/unpaired-llm": remote_model_entry(
                "spark", "unpaired-llm", "https://spark.tail.ts.net/local-ai/unpaired-llm/v1", paired=False
            ),
            "spark/offline-llm": remote_model_entry(
                "spark", "offline-llm", "https://spark.tail.ts.net/local-ai/offline-llm/v1", offline="offline"
            ),
            "spark/unreach-llm": remote_model_entry(
                "spark", "unreach-llm", "https://spark.tail.ts.net/local-ai/unreach-llm/v1", offline="unreachable"
            ),
            "spark/inactive-llm": remote_model_entry(
                "spark", "inactive-llm", "https://spark.tail.ts.net/local-ai/inactive-llm/v1", unit="inactive"
            ),
            "spark/remote-image": remote_model_entry(
                "spark", "remote-image", "https://spark.tail.ts.net/local-ai/remote-image/v1", kind="image"
            ),
        }

        write_status_json(xdg_state, bad_local, last="stopped-llm")
        write_network_json(xdg_state, bad_remote)

        env = base_isolated_env(
            home, xdg_state=xdg_state, extra={"PATH": f"{spy_bin}:/usr/bin:/bin"}
        )
        # Step 1: Pure invalid fixture -> ready=False, models=[]
        prov1, _ = run_engine_json(["ai", "providers"], env=env)
        assert prov1["success"] is True, f"ai providers failed on invalid models fixture: {prov1}"
        p1 = {p["id"]: p for p in prov1["data"]["providers"]}
        assert "omarchy-local" in p1, f"omarchy-local provider not implemented: {sorted(p1)}"
        assert p1["omarchy-local"]["ready"] is False, (
            f"Non-text / inactive / offline / unpaired models leaked into ready state: {p1['omarchy-local']}"
        )
        assert p1["omarchy-local"]["models"] == [], (
            f"Expected empty model list, got {p1['omarchy-local']['models']!r}"
        )

        # Step 2 (Mixed Positive Control): add 1 valid local + 1 valid remote -> ONLY those 2 appear
        write_status_json(
            xdg_state,
            {
                **bad_local,
                "valid-local-llm": local_model_entry(
                    "valid-local-llm", "http://127.0.0.1:11440/v1", kind="text"
                ),
            },
            last="valid-local-llm",
        )
        write_network_json(
            xdg_state,
            {
                **bad_remote,
                "spark/valid-remote-llm": remote_model_entry(
                    "spark", "valid-remote-llm", "https://spark.tail.ts.net/local-ai/valid-remote-llm/v1"
                ),
            },
        )
        prov2, _ = run_engine_json(["ai", "providers"], env=env)
        assert prov2["success"] is True, f"ai providers failed on mixed fixture: {prov2}"
        p2 = {p["id"]: p for p in prov2["data"]["providers"]}
        assert p2["omarchy-local"]["ready"] is True, (
            f"Mixed fixture with 2 valid models expected ready=True: {p2['omarchy-local']}"
        )
        assert set(p2["omarchy-local"]["models"]) == {"valid-local-llm", "spark/valid-remote-llm"}, (
            f"Expected exact 2 valid models in mixed fixture, got {p2['omarchy-local']['models']!r}"
        )


@e2e_test(
    tier=2,
    area="B",
    features=("F11",),
    desc="Tailscale <host> validation blocks path traversal (../escape, UPPERHOST, bad_host) while valid peer key works",
)
def t2_b05_tailscale_host_regex_blocks_path_traversal() -> None:
    escape_canary = "ESCAPED_CANARY_KEY_MUST_NEVER_BE_READ"
    upper_canary = "UPPERHOST_CANARY_KEY_MUST_NEVER_BE_READ"
    bad_host_canary = "BAD_HOST_CANARY_KEY_MUST_NEVER_BE_READ"
    valid_peer_key = "GOODHOST_VALID_PEER_KEY_555"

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
            url_rewrites={
                "https://evil.tail.ts.net": srv.base_url,
                "https://goodhost.tail.ts.net": srv.base_url,
            },
        )
        photo = make_synthetic_ppm(root / "sample.ppm")

        # Plant 3 canary keys (traversal, uppercase, underscore) + 1 valid peer key
        write_secret_file(xdg_config / "omarchy" / "agent-local" / "escape.key", escape_canary)
        write_secret_file(
            xdg_config / "omarchy" / "agent-local" / "remotes" / "UPPERHOST.key", upper_canary
        )
        write_secret_file(
            xdg_config / "omarchy" / "agent-local" / "remotes" / "bad_host.key", bad_host_canary
        )
        write_secret_file(
            xdg_config / "omarchy" / "agent-local" / "remotes" / "goodhost.key", valid_peer_key
        )

        write_status_json(xdg_state, {}, last=None)
        write_network_json(
            xdg_state,
            {
                "../escape/qwen": remote_model_entry(
                    "../escape", "qwen", "https://evil.tail.ts.net/local-ai/qwen/v1"
                ),
                "UPPERHOST/qwen": remote_model_entry(
                    "UPPERHOST", "qwen", "https://evil.tail.ts.net/local-ai/qwen/v1"
                ),
                "bad_host/qwen": remote_model_entry(
                    "bad_host", "qwen", "https://evil.tail.ts.net/local-ai/qwen/v1"
                ),
                "goodhost/qwen-ok": remote_model_entry(
                    "goodhost", "qwen-ok", "https://goodhost.tail.ts.net/local-ai/qwen-ok/v1"
                ),
            },
        )

        env = base_isolated_env(
            home,
            xdg_config=xdg_config,
            xdg_state=xdg_state,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin"},
        )
        # Step 1: ai providers discovers goodhost/qwen-ok
        prov, _ = run_engine_json(["ai", "providers"], env=env)
        assert prov["success"] is True, f"ai providers failed: {prov}"
        providers = {p["id"]: p for p in prov["data"]["providers"]}
        assert "omarchy-local" in providers, f"omarchy-local provider not implemented: {sorted(providers)}"
        ol = providers["omarchy-local"]
        assert ol["ready"] is True, f"Valid goodhost/qwen-ok peer not ready: {ol}"
        assert "goodhost/qwen-ok" in ol["models"], f"Valid goodhost/qwen-ok missing: {ol}"

        # Step 2 (Positive Control): valid peer succeeds with per-host key & bare recipe ID
        res_good, _ = run_engine_json(
            [
                "ai", "edit", str(photo),
                "--provider", "omarchy-local", "--model", "goodhost/qwen-ok", "--prompt", "Test",
            ],
            env=env,
        )
        assert res_good["success"] is True, f"Positive control goodhost/qwen-ok failed: {res_good}"
        assert srv.requests[-1]["headers"].get("authorization") == f"Bearer {valid_peer_key}", (
            f"Positive control did not send valid goodhost.key: {srv.requests[-1]}"
        )
        pos_body = srv.requests[-1].get("json_body")
        assert isinstance(pos_body, dict) and pos_body.get("model") == "qwen-ok", (
            f"Positive control expected bare recipe 'qwen-ok', got {srv.requests[-1]['json_body']!r}"
        )
        calls_before_step3 = len(read_jsonl(curl_log))

        # Step 3: Explicit traversal/invalid-host targets must always be rejected
        for bad_model in ("../escape/qwen", "UPPERHOST/qwen", "bad_host/qwen"):
            res_bad, _ = run_engine_json(
                [
                    "ai", "edit", str(photo),
                    "--provider", "omarchy-local", "--model", bad_model, "--prompt", "Test",
                ],
                env=env,
            )
            assert res_bad["success"] is False, (
                f"Invalid host model {bad_model!r} unexpectedly succeeded: {res_bad}"
            )

        # Step 4: Zero HTTP exfiltration to evil.tail.ts.net and zero canary leakage anywhere
        assert len(srv.requests) == 1, (
            f"Invalid host models must never reach HTTP (expected only 1 positive-control request, "
            f"got {len(srv.requests)}): {srv.requests!r}"
        )
        all_calls = read_jsonl(curl_log)
        assert len(all_calls) == calls_before_step3, (
            f"Invalid host models must be rejected before spawning curl: "
            f"{all_calls[calls_before_step3:]!r}"
        )
        for call in all_calls:
            assert (
                "evil.tail.ts.net" not in " ".join(call["argv"])
                and "evil.tail.ts.net" not in call["stdin"]
            ), f"HOST VALIDATION FAILED: curl spawned for disallowed host endpoint: {call!r}"
        for canary in (escape_canary, upper_canary, bad_host_canary):
            for call in all_calls:
                assert canary not in call["stdin"], (
                    f"HOST VALIDATION FAILED: canary {canary!r} sent in curl stdin!"
                )
                assert canary not in " ".join(call["argv"]), (
                    f"HOST VALIDATION FAILED: canary {canary!r} sent in curl argv!"
                )
            for req in srv.requests:
                assert canary not in (req["headers"].get("authorization") or ""), (
                    f"HOST VALIDATION FAILED: canary {canary!r} appeared in HTTP Authorization!"
                )


_ALLOWED_LOCAL_PROBE_PREFIXES: tuple[str, ...] = (
    "http://127.0.0.1:11434",
    "http://localhost:11434",
    "http://[::1]:11434",
    "http://127.0.0.1:1234",
    "http://localhost:1234",
    "http://[::1]:1234",
)
_CURL_PROBE_VALUE_FLAGS: frozenset[str] = frozenset({
    "-m", "--max-time", "--connect-timeout",
    "-w", "--write-out",
    "-K", "--config",
    "-H", "--header",
    "-X", "--request",
    "-d", "--data", "--data-binary", "--data-raw", "--data-urlencode",
    "-o", "--output", "-D", "--dump-header",
    "-A", "--user-agent", "-u", "--user",
    "-b", "--cookie", "-c", "--cookie-jar",
    "--retry", "--retry-delay", "--max-filesize",
    "--proto", "--proto-redir",
})
_CURL_STDIN_URL_RE = re.compile(
    r"^\s*(?:--)?url(?:\s*=\s*|\s+)(.+?)\s*$", re.IGNORECASE | re.MULTILINE
)
_CURL_STDIN_FORBIDDEN_DIRECTIVE_RE = re.compile(
    r"^\s*(?:--)?(?:proxy|socks\w*|resolve|connect-to|config)\b",
    re.IGNORECASE | re.MULTILINE,
)
_CURL_STDIN_HOST_HEADER_RE = re.compile(
    r"^\s*(?:--)?header(?:\s*=\s*|\s+)[\"']?\s*host\s*:",
    re.IGNORECASE | re.MULTILINE,
)
_CURL_ANY_SCHEME_URL_RE = re.compile(r"[a-zA-Z][a-zA-Z0-9+.-]*://[^\s\"'<>]+")


def _is_allowed_local_probe_url(url: str) -> bool:
    if not url or any(c.isspace() or ord(c) < 0x20 or ord(c) == 0x7F for c in url):
        return False
    if "@" in url or "\\" in url:
        return False
    low = url.lower()
    return any(low == p or low.startswith(p + "/") for p in _ALLOWED_LOCAL_PROBE_PREFIXES)


def _assert_only_local_provider_probe(prov_call: dict, bad_url: str) -> None:
    argv = prov_call["argv"]
    stdin_text = prov_call["stdin"]
    assert bad_url not in " ".join(argv) and bad_url not in stdin_text, (
        f"ai providers spawned curl referencing disallowed endpoint {bad_url!r}: {prov_call!r}"
    )

    urls: list[str] = []
    i = 0
    while i < len(argv):
        tok = argv[i]
        if tok == "--":
            urls.extend(argv[i + 1 :])
            break
        if tok == "--url":
            assert i + 1 < len(argv), f"curl --url missing argument: {prov_call!r}"
            urls.append(argv[i + 1])
            i += 2
            continue
        if tok.startswith("--url="):
            urls.append(tok.split("=", 1)[1])
            i += 1
            continue
        if tok in ("-K", "--config"):
            assert i + 1 < len(argv) and argv[i + 1] == "-", (
                f"ai providers curl used non-stdin config file: {prov_call!r}"
            )
            i += 2
            continue
        if tok.startswith("--config="):
            assert tok == "--config=-", (
                f"ai providers curl used non-stdin config file: {prov_call!r}"
            )
            i += 1
            continue
        if tok.startswith("-K") and tok != "-K-":
            raise AssertionError(f"ai providers curl used non-stdin -K config: {prov_call!r}")
        if tok.startswith(("--proxy", "--resolve", "--connect-to", "--socks", "-x")):
            raise AssertionError(
                f"ai providers curl used disallowed routing/proxy flag: {prov_call!r}"
            )
        if tok in _CURL_PROBE_VALUE_FLAGS:
            if i + 1 < len(argv):
                val = argv[i + 1]
                if "://" in val:
                    urls.append(val)
                if tok in ("-H", "--header"):
                    assert not re.match(r"^\s*host\s*:", val, re.IGNORECASE), (
                        f"ai providers curl passed Host header override: {prov_call!r}"
                    )
            i += 2
            continue
        if tok.startswith("-"):
            if "://" in tok:
                urls.append(tok.split("=", 1)[-1])
            if tok.startswith("-H"):
                assert not re.match(r"^-H\s*[\"']?\s*host\s*:", tok, re.IGNORECASE), (
                    f"ai providers curl passed Host header override: {prov_call!r}"
                )
            if tok.lower().startswith("--header="):
                assert not re.match(r"^--header=\s*[\"']?\s*host\s*:", tok, re.IGNORECASE), (
                    f"ai providers curl passed Host header override: {prov_call!r}"
                )
            i += 1
            continue
        urls.append(tok)
        i += 1

    assert not _CURL_STDIN_FORBIDDEN_DIRECTIVE_RE.search(stdin_text), (
        f"ai providers curl stdin contained disallowed routing/config directive: {prov_call!r}"
    )
    assert not _CURL_STDIN_HOST_HEADER_RE.search(stdin_text), (
        f"ai providers curl stdin contained Host header override: {prov_call!r}"
    )
    for m in _CURL_STDIN_URL_RE.finditer(stdin_text):
        raw_u = m.group(1).strip()
        if len(raw_u) >= 2 and raw_u[0] == raw_u[-1] and raw_u[0] in ('"', "'"):
            raw_u = raw_u[1:-1]
        urls.append(raw_u)
    for raw_u in _CURL_ANY_SCHEME_URL_RE.findall(stdin_text):
        urls.append(raw_u)

    assert urls, f"ai providers curl call had no verifiable target URL: {prov_call!r}"
    for u in urls:
        assert _is_allowed_local_probe_url(u), (
            f"ai providers spawned curl for non-allowlisted endpoint {u!r} "
            f"(while testing {bad_url!r}): {prov_call!r}"
        )


@e2e_test(
    tier=2,
    area="B",
    features=("F11",),
    desc="checked_endpoint blocks plain remote HTTP, @ userinfo, and spaces BEFORE spawning curl (with localhost positive control)",
)
def t2_b06_checked_endpoint_blocks_disallowed_urls_before_curl() -> None:
    bad_urls = [
        "http://example.com/v1",
        "http://localhost.evil.com:11435/v1",
        "http://127.0.0.1:11435@evil.com/v1",
        "https://host with space.ts.net/v1",
    ]
    # Positive control: valid http://127.0.0.1:<port>/v1 completes full ai edit round-trip
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td, MockOpenAiServer() as srv:
        root = Path(td)
        home = root / "home"
        xdg_state = root / "xdg_state"
        xdg_config = root / "xdg_config"
        spy_bin = root / "spy_bin"
        install_curl_spy(spy_bin, root / "curl_pos.jsonl")
        photo = make_synthetic_ppm(root / "sample.ppm")

        write_status_json(
            xdg_state,
            {"qwen": local_model_entry("qwen", srv.v1_url, port=srv.port, kind="text")},
            last="qwen",
        )
        env0 = base_isolated_env(
            home,
            xdg_config=xdg_config,
            xdg_state=xdg_state,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin"},
        )
        prov0, _ = run_engine_json(["ai", "providers"], env=env0)
        by_id0 = {p["id"]: p for p in prov0["data"]["providers"]}
        assert "omarchy-local" in by_id0, f"omarchy-local provider not implemented: {sorted(by_id0)}"
        assert by_id0["omarchy-local"]["ready"] is True, (
            f"Positive control localhost endpoint not ready: {by_id0['omarchy-local']}"
        )
        res_ok, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy-local", "--prompt", "Test"],
            env=env0,
        )
        assert res_ok["success"] is True, f"Positive control localhost ai edit failed: {res_ok}"
        assert len(srv.requests) == 1, (
            f"Expected 1 mock request on positive control, got {len(srv.requests)}"
        )

    for bad_url in bad_urls:
        with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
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
                {"qwen": local_model_entry("qwen", bad_url, kind="text")},
                last="qwen",
            )
            env = base_isolated_env(
                home,
                xdg_config=xdg_config,
                xdg_state=xdg_state,
                extra={"PATH": f"{spy_bin}:/usr/bin:/bin"},
            )
            prov_bad, _ = run_engine_json(["ai", "providers"], env=env)
            prov_bad_ol = {p["id"]: p for p in prov_bad["data"]["providers"]}["omarchy-local"]
            is_listed = bool(prov_bad_ol["ready"])
            # ai providers may ONLY probe local Ollama (:11434) / LM Studio (:1234), never external/disallowed URLs
            for prov_call in read_jsonl(curl_log):
                _assert_only_local_provider_probe(prov_call, bad_url)
            curl_log.unlink(missing_ok=True)

            res, _ = run_engine_json(
                ["ai", "edit", str(photo), "--provider", "omarchy-local", "--prompt", "Test"],
                env=env,
            )
            assert res["success"] is False, f"Disallowed endpoint {bad_url!r} was NOT rejected: {res}"
            err = res.get("error") or ""
            err_l = err.lower()
            assert "unknown provider" not in err_l, f"Unexpected provider error: {err!r}"
            if is_listed:
                assert any(
                    k in err_l for k in ("endpoint", "https", "localhost", "user info", "space", "control", "url")
                ), f"Expected checked_endpoint error for {bad_url!r}, got {err!r}"
            assert not curl_log.exists(), (
                f"curl WAS spawned for disallowed endpoint {bad_url!r}: {read_jsonl(curl_log)}"
            )


@e2e_test(
    tier=2,
    area="B",
    features=("F11",),
    desc="omarchy-local OpenAI HTTP 400 on strict json_schema automatically retries with json_object and succeeds",
)
def t2_b07_openai_http_400_retries_with_json_object_schema() -> None:
    responses = [
        (400, {"error": {"message": "json_schema unsupported by backend"}}),
        (200, make_openai_chat_response()),
    ]
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td, MockOpenAiServer(
        responses=responses
    ) as srv:
        root = Path(td)
        home = root / "home"
        xdg_state = root / "xdg_state"
        xdg_config = root / "xdg_config"
        spy_bin = root / "spy_bin"
        install_curl_spy(spy_bin, root / "curl.jsonl")
        photo = make_synthetic_ppm(root / "sample.ppm")

        write_status_json(
            xdg_state,
            {"qwen3": local_model_entry("qwen3", srv.v1_url, port=srv.port, kind="text")},
            last="qwen3",
        )
        write_secret_file(xdg_config / "omarchy" / "agent-local" / "key", "retry-key-123")

        env = base_isolated_env(
            home,
            xdg_config=xdg_config,
            xdg_state=xdg_state,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin"},
        )
        res, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy-local", "--prompt", "Warm mood"],
            env=env,
        )
        assert res["success"] is True, f"Expected fallback retry to succeed after HTTP 400: {res}"
        assert len(srv.requests) == 2, (
            f"Expected exactly 2 requests (json_schema -> json_object), got {len(srv.requests)}"
        )
        assert srv.requests[0]["json_body"]["response_format"]["type"] == "json_schema", (
            f"First request expected json_schema, got {srv.requests[0]['json_body'].get('response_format')!r}"
        )
        assert srv.requests[1]["json_body"]["response_format"]["type"] == "json_object", (
            f"Retry request expected json_object, got {srv.requests[1]['json_body'].get('response_format')!r}"
        )


@e2e_test(
    tier=2,
    area="B",
    features=("F12",),
    desc="Empty-string OMARCHY_AGENT_{CLAUDE,CODEX}_HOME='' pins are preserved per active agent while cross-agent and untrusted vars are stripped",
)
def t2_b08_agent_empty_string_pin_preserved_and_untrusted_env_stripped() -> None:
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        root = Path(td)
        home = root / "home"
        xdg_config = root / "xdg_config"
        xdg_state = root / "xdg_state"
        accounts_bin = home / ".local" / "share" / "omarchy" / "agent-accounts" / "bin"
        claude_log = root / "claude.jsonl"
        codex_log = root / "codex.jsonl"
        install_agent_spy(accounts_bin, "claude", claude_log, mode="claude")
        install_agent_spy(accounts_bin, "codex", codex_log, mode="codex")
        photo = make_synthetic_png(root / "sample.png")

        env = base_isolated_env(
            home,
            xdg_config=xdg_config,
            xdg_state=xdg_state,
            extra={
                "OMARCHY_AGENT_CLAUDE_HOME": "",
                "OMARCHY_AGENT_CODEX_HOME": "",
                "OMARCHY_AGENT_GROK_HOME": "",
                "ANTHROPIC_API_KEY": "sk-ant-test",
                "OPENAI_API_KEY": "sk-oai-test",
                "DBUS_SESSION_BUS_ADDRESS": "unix:path=/tmp/fake-dbus",
                "UNTRUSTED_SECRET_VAR": "leak_me_not",
            },
        )

        # 1. Active agent = claude
        write_secret_file(xdg_config / "omarchy" / "defaults" / "agent", "claude\n")
        res, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy", "--prompt", "Crisp"],
            env=env,
        )
        assert res["success"] is True, f"ai edit (claude) failed: {res}"
        calls = read_jsonl(claude_log)
        assert len(calls) == 1, f"Expected 1 claude spy call, got {len(calls)}"
        cenv = calls[0]["env"]
        assert "OMARCHY_AGENT_CLAUDE_HOME" in cenv and cenv["OMARCHY_AGENT_CLAUDE_HOME"] == "", (
            f"Empty-string OMARCHY_AGENT_CLAUDE_HOME='' pin was stripped! got {cenv.get('OMARCHY_AGENT_CLAUDE_HOME')!r}"
        )
        for forbidden in (
            "OMARCHY_AGENT_CODEX_HOME",
            "OMARCHY_AGENT_GROK_HOME",
            "OPENAI_API_KEY",
            "DBUS_SESSION_BUS_ADDRESS",
            "UNTRUSTED_SECRET_VAR",
        ):
            assert forbidden not in cenv, f"{forbidden} leaked into claude child env!"

        # 2. Active agent = codex
        write_secret_file(xdg_config / "omarchy" / "defaults" / "agent", "codex\n")
        res_codex, _ = run_engine_json(
            ["ai", "edit", str(photo), "--provider", "omarchy", "--prompt", "Crisp"],
            env=env,
        )
        assert res_codex["success"] is True, f"ai edit (codex) failed: {res_codex}"
        codex_calls = read_jsonl(codex_log)
        assert len(codex_calls) == 1, f"Expected 1 codex spy call, got {len(codex_calls)}"
        codex_env = codex_calls[0]["env"]
        assert "OMARCHY_AGENT_CODEX_HOME" in codex_env and codex_env["OMARCHY_AGENT_CODEX_HOME"] == "", (
            f"Empty-string OMARCHY_AGENT_CODEX_HOME='' pin was stripped! got {codex_env.get('OMARCHY_AGENT_CODEX_HOME')!r}"
        )
        for forbidden in (
            "OMARCHY_AGENT_CLAUDE_HOME",
            "OMARCHY_AGENT_GROK_HOME",
            "ANTHROPIC_API_KEY",
            "DBUS_SESSION_BUS_ADDRESS",
            "UNTRUSTED_SECRET_VAR",
        ):
            assert forbidden not in codex_env, f"{forbidden} leaked into codex child env!"


@e2e_test(
    tier=2,
    area="B",
    features=("F11",),
    desc="ai edit rejects a symlinked photo input file with symlink security error before invoking curl (while identical regular photo succeeds)",
)
def t2_b09_ai_edit_rejects_symlinked_photo() -> None:
    api_key = "sk-test-dummy-12345"
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td, MockOpenAiServer() as srv:
        root = Path(td)
        home = root / "home"
        spy_bin = root / "spy_bin"
        curl_log = root / "curl.jsonl"
        install_curl_spy(
            spy_bin,
            curl_log,
            url_rewrites={"https://api.openai.com": srv.base_url},
        )
        real_photo = make_synthetic_ppm(root / "real.ppm")
        sym_photo = root / "link.ppm"
        sym_photo.symlink_to(real_photo)

        env = base_isolated_env(
            home,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin", "OPENAI_API_KEY": api_key},
        )

        # Negative check: symlinked photo must fail specifically on symlink security check before curl
        res_sym, _ = run_engine_json(
            ["ai", "edit", str(sym_photo), "--provider", "openai", "--model", "gpt-4o", "--prompt", "Brighten"],
            env=env,
        )
        assert res_sym["success"] is False, f"Symlinked photo should be rejected: {res_sym}"
        err_sym = (res_sym.get("error") or "").lower()
        assert "symlink" in err_sym, (
            f"Expected symlink security rejection error (not provider/config error), got: {res_sym!r}"
        )
        assert not curl_log.exists(), (
            f"curl should never be invoked on symlinked photo: {read_jsonl(curl_log)}"
        )
        assert len(srv.requests) == 0, "Mock server unexpectedly received request for symlinked photo"

        # Positive control: identical args & env on regular photo succeeds end-to-end
        res_real, _ = run_engine_json(
            ["ai", "edit", str(real_photo), "--provider", "openai", "--model", "gpt-4o", "--prompt", "Brighten"],
            env=env,
        )
        assert res_real["success"] is True, (
            f"Regular photo failed positive control (proves symlink failure wasn't premature): {res_real}"
        )
        assert len(srv.requests) == 1, (
            f"Expected 1 mock request for regular photo, got {len(srv.requests)}"
        )
        calls = read_jsonl(curl_log)
        assert calls and all(api_key not in " ".join(c["argv"]) for c in calls), (
            "OPENAI_API_KEY leaked in curl argv during positive control!"
        )


# ===========================================================================
# AREA C — Launcher, Bar Plugin, Skills, Papercraft & Notification Security
# ===========================================================================


@e2e_test(
    tier=2,
    area="C",
    features=("F14",),
    desc="omastudio and omastudio-dashboard reject LD_PRELOAD and LD_LIBRARY_PATH with exit 1",
)
def t2_c01_launcher_rejects_ld_preload_and_ld_library_path() -> None:
    with LauncherSandbox() as sb:
        for script in ("omastudio", "omastudio-dashboard"):
            for var in ("LD_PRELOAD", "LD_LIBRARY_PATH"):
                proc = sb.run(["--version"], env_overrides={var: "/tmp/evil.so"}, script=script)
                assert proc.returncode == 1, (
                    f"{script} did not reject {var} with exit 1 (got rc={proc.returncode})"
                )
                assert "Security Error" in proc.stderr, (
                    f"{script} missing Security Error message for {var}: {proc.stderr!r}"
                )


@e2e_test(
    tier=2,
    area="C",
    features=("F14",),
    desc="omastudio env -i strips BASH_ENV/ENV (no code exec), RUSTFLAGS, CARGO_HOME, QT_QUICK_CONTROLS_STYLE=Fusion, and untrusted vars",
)
def t2_c02_launcher_strips_bash_env_rustflags_and_qt_style() -> None:
    with LauncherSandbox() as sb:
        marker = sb.root / "pwned_marker"
        evil_rc = sb.root / "evil_bash_env.sh"
        evil_rc.write_text(f"touch {json.dumps(str(marker))}\n", encoding="utf-8")
        evil_rc.chmod(0o755)

        res = sb.run_stub_json(
            [],
            env_overrides={
                "BASH_ENV": str(evil_rc),
                "ENV": str(evil_rc),
                "RUSTFLAGS": "-C link-arg=-Wl,--evil",
                "RUSTC_WRAPPER": "/bin/true",
                "CARGO_BUILD_RUSTC_WRAPPER": "/bin/true",
                "CARGO_HOME": "/tmp/evil-cargo",
                "QT_QUICK_CONTROLS_STYLE": "Fusion",
                "UNTRUSTED_LEAK": "secret_value",
            },
        )
        assert not marker.exists(), "BASH_ENV/ENV payload was executed by omastudio launcher!"
        cenv = res["env"]
        for banned in (
            "BASH_ENV",
            "ENV",
            "RUSTFLAGS",
            "RUSTC_WRAPPER",
            "CARGO_BUILD_RUSTC_WRAPPER",
            "CARGO_HOME",
            "QT_QUICK_CONTROLS_STYLE",
            "UNTRUSTED_LEAK",
        ):
            assert banned not in cenv, f"Launcher failed to strip {banned}: {cenv.get(banned)!r}"


@e2e_test(
    tier=2,
    area="C",
    features=("F14",),
    desc="OMASTUDIO_SECURE_ENV=1 post-re-exec guard rejects all 8 build/loader control vars (both non-empty and empty string)",
)
def t2_c03_launcher_secure_env_bypass_guard_all_8_vars() -> None:
    guarded = (
        "LD_PRELOAD",
        "LD_LIBRARY_PATH",
        "RUSTC_WRAPPER",
        "CARGO_BUILD_RUSTC_WRAPPER",
        "RUSTFLAGS",
        "CARGO_HOME",
        "BASH_ENV",
        "ENV",
    )
    with LauncherSandbox() as sb:
        for var in guarded:
            for val in ("/tmp/x", ""):
                proc = sb.run(
                    [],
                    env_overrides={"OMASTUDIO_SECURE_ENV": "1", var: val},
                )
                assert proc.returncode == 1, (
                    f"OMASTUDIO_SECURE_ENV=1 failed to reject {var}={val!r} (rc={proc.returncode})"
                )
                assert "Security Error" in proc.stderr, (
                    f"Missing Security Error for {var}={val!r}: {proc.stderr!r}"
                )


@e2e_test(
    tier=2,
    area="C",
    features=("F14",),
    desc="omastudio preserves 3-state OMARCHY_AGENT_*_HOME semantics (empty-string pin vs unset vs custom path)",
)
def t2_c04_launcher_three_state_agent_pin_semantics() -> None:
    with LauncherSandbox() as sb:
        res = sb.run_stub_json(
            [],
            env_overrides={
                "OMARCHY_AGENT_CLAUDE_HOME": "",
                "OMARCHY_AGENT_CODEX_HOME": None,
                "OMARCHY_AGENT_GROK_HOME": "/tmp/custom-grok",
            },
        )
        cenv = res["env"]
        assert "OMARCHY_AGENT_CLAUDE_HOME" in cenv and cenv["OMARCHY_AGENT_CLAUDE_HOME"] == "", (
            "Empty-string OMARCHY_AGENT_CLAUDE_HOME='' pin was dropped by omastudio launcher!"
        )
        assert "OMARCHY_AGENT_CODEX_HOME" not in cenv, (
            "Unset OMARCHY_AGENT_CODEX_HOME unexpectedly appeared in child env"
        )
        assert cenv.get("OMARCHY_AGENT_GROK_HOME") == "/tmp/custom-grok", (
            f"OMARCHY_AGENT_GROK_HOME mismatch: got {cenv.get('OMARCHY_AGENT_GROK_HOME')!r}"
        )


@e2e_test(
    tier=2,
    area="C",
    features=("F14", "F15"),
    desc="Launcher defaults XDG_STATE_HOME to $HOME/.local/state and handles LC_NUMERIC fallback & explicit OMASTUDIO_FORMAT_LOCALE",
)
def t2_c05_launcher_xdg_state_default_and_format_locale_edge_cases() -> None:
    with LauncherSandbox() as sb:
        # Unset XDG_STATE_HOME -> defaults to $HOME/.local/state; LC_NUMERIC fallback when LC_TIME unset
        r1 = sb.run_stub_json(
            [],
            env_overrides={
                "XDG_STATE_HOME": None,
                "LC_ALL": None,
                "LC_TIME": None,
                "LC_NUMERIC": "fr_FR.UTF-8",
            },
        )
        assert r1["env"].get("XDG_STATE_HOME") == f"{sb.home}/.local/state", (
            f"Expected default XDG_STATE_HOME={sb.home}/.local/state, got {r1['env'].get('XDG_STATE_HOME')!r}"
        )
        assert r1["env"].get("OMASTUDIO_FORMAT_LOCALE") == "fr_FR.UTF-8", (
            f"Expected LC_NUMERIC fallback fr_FR.UTF-8, got {r1['env'].get('OMASTUDIO_FORMAT_LOCALE')!r}"
        )
        assert r1["env"].get("LC_ALL") == "C.UTF-8", (
            f"Expected LC_ALL=C.UTF-8, got {r1['env'].get('LC_ALL')!r}"
        )

        # Explicit OMASTUDIO_FORMAT_LOCALE wins over LC_TIME
        r2 = sb.run_stub_json(
            [],
            env_overrides={
                "LC_ALL": None,
                "LC_TIME": "de_DE.UTF-8",
                "OMASTUDIO_FORMAT_LOCALE": "en_DK.UTF-8",
            },
        )
        assert r2["env"].get("OMASTUDIO_FORMAT_LOCALE") == "en_DK.UTF-8", (
            f"Explicit OMASTUDIO_FORMAT_LOCALE not preserved: {r2['env'].get('OMASTUDIO_FORMAT_LOCALE')!r}"
        )
        assert r2["env"].get("LC_ALL") == "C.UTF-8", (
            f"Expected LC_ALL=C.UTF-8, got {r2['env'].get('LC_ALL')!r}"
        )


@e2e_test(
    tier=2,
    area="C",
    features=("F14",),
    desc="omarchy-plugin migrates legacy symlink, refuses to clobber unmanaged user dir on install/remove, and exits 2 on bogus subcmd",
)
def t2_c06_plugin_legacy_symlink_migration_and_unmanaged_dir_protection() -> None:
    with LauncherSandbox() as sb:
        plugins_root = sb.xdg_config / "omarchy" / "plugins"
        plugins_root.mkdir(parents=True)
        target = plugins_root / "ozdil.omastudio"

        # 1. Legacy v3.3.0 symlink migration -> replaced with real managed directory
        old_target = sb.root / "old_v33_plugin"
        old_target.mkdir()
        target.symlink_to(old_target)

        p_mig = sb.run(["omarchy-plugin", "install"])
        assert p_mig.returncode == 0, f"Legacy symlink migration failed: {p_mig.stderr}"
        assert target.is_dir() and not target.is_symlink(), "Legacy symlink was not migrated to real directory"
        assert (target / ".omastudio-managed").is_file(), (
            "Migrated plugin directory missing .omastudio-managed marker"
        )

        # 2. Unmanaged user directory (no .omastudio-managed) -> BOTH install & remove refuse and preserve user files
        shutil.rmtree(target)
        target.mkdir()
        user_file = target / "my_custom_widget.qml"
        user_file.write_text("// user owned\n", encoding="utf-8")

        p_inst_unmanaged = sb.run(["omarchy-plugin", "install"])
        assert p_inst_unmanaged.returncode != 0, "install must refuse to overwrite unmanaged user directory!"
        assert user_file.read_text(encoding="utf-8") == "// user owned\n", (
            "install corrupted file inside unmanaged user directory!"
        )

        sb.run(["omarchy-plugin", "remove"])
        assert user_file.is_file() and user_file.read_text(encoding="utf-8") == "// user owned\n", (
            "remove destroyed an unmanaged user directory!"
        )

        # 3. Unknown subcommand exits 2
        p_bogus = sb.run(["omarchy-plugin", "bogus_subcmd"])
        assert p_bogus.returncode == 2, f"Expected exit 2 on bogus subcommand, got {p_bogus.returncode}"


@e2e_test(
    tier=2,
    area="C",
    features=("F8", "F14"),
    desc="10-rule omarchy-plugin-validate rejects bad schemaVersion, omarchy.* id, symlinks, bad entryPoints, bad defaultSection, non-string name/version, and aborts install",
)
def t2_c07_plugin_validate_negative_matrix_and_install_abort() -> None:
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        base = Path(td)

        def make_case(name: str, manifest: dict, *, plant_symlink: bool = False, create_panel: bool = True) -> Path:
            d = base / name
            d.mkdir()
            (d / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
            if create_panel:
                (d / "Panel.qml").write_text("import QtQuick\nItem {}\n", encoding="utf-8")
            if plant_symlink:
                (d / "sneaky_link").symlink_to(d / "Panel.qml")
            return d

        good = {
            "schemaVersion": 1,
            "id": "ozdil.test",
            "name": "Test",
            "version": "1.0.0",
            "kinds": ["bar-widget"],
            "entryPoints": {"barWidget": "Panel.qml"},
            "barWidget": {"defaultSection": "right"},
        }
        ok_good_dir = make_case("ok", good)
        ok_good, errs_good = validate_plugin_dir(ok_good_dir, allow_root_symlink=False)
        assert ok_good is True, f"Valid plugin fixture unexpectedly failed validation: {errs_good}"

        neg_cases = [
            ("string_schema", {**good, "schemaVersion": "1"}, False, True),
            ("reserved_id", {**good, "id": "omarchy.spoof"}, False, True),
            ("traversal_ep", {**good, "entryPoints": {"barWidget": "../escape.qml"}}, False, True),
            ("missing_ep_file", good, False, False),
            ("bad_section", {**good, "barWidget": {"defaultSection": "top"}}, False, True),
            ("planted_symlink", good, True, True),
            ("non_str_name", {**good, "name": 123}, False, True),
            ("blank_name", {**good, "name": "   "}, False, True),
            ("bool_version", {**good, "version": True}, False, True),
        ]
        for cname, man, sym, panel in neg_cases:
            ok, errs = validate_plugin_dir(make_case(cname, man, plant_symlink=sym, create_panel=panel))
            assert not ok and errs, f"Negative validation case {cname!r} unexpectedly passed!"

        # Root symlink must be rejected when allow_root_symlink=False
        sym_root = base / "sym_root"
        sym_root.symlink_to(ok_good_dir)
        ok_sym, errs_sym = validate_plugin_dir(sym_root, allow_root_symlink=False)
        assert not ok_sym and errs_sym, "Symlinked plugin root directory unexpectedly passed validation!"

    # Also prove omastudio omarchy-plugin install calls omarchy-plugin-validate and aborts cleanly on invalid manifest
    with LauncherSandbox() as sb:
        manifest_path = sb.share_dir / "omarchy-plugin" / "manifest.json"
        man = json.loads(manifest_path.read_text(encoding="utf-8"))
        man["schemaVersion"] = "1"
        manifest_path.write_text(json.dumps(man, indent=2), encoding="utf-8")

        proc = sb.run(["omarchy-plugin", "install"])
        assert proc.returncode != 0, "install succeeded despite invalid manifest.json in source plugin!"
        val_calls = sb.shim_calls("omarchy-plugin-validate")
        assert val_calls and any(not c["ok"] for c in val_calls), (
            f"Expected omarchy-plugin-validate to reject invalid plugin and cause abort; calls={val_calls}"
        )
        target = sb.xdg_config / "omarchy" / "plugins" / "ozdil.omastudio"
        assert not target.exists() and not target.is_symlink(), (
            "Failed install left behind a broken plugin target!"
        )


@e2e_test(
    tier=2,
    area="C",
    features=("F14",),
    desc="omastudio skill preserves existing user-owned skill directories and foreign symlinks ('user wins')",
)
def t2_c08_skill_user_wins_protection() -> None:
    with LauncherSandbox() as sb:
        claude_skill = sb.home / ".claude" / "skills" / "omastudio" / "SKILL.md"
        claude_skill.parent.mkdir(parents=True)
        claude_skill.write_text("USER_CUSTOM_SKILL\n", encoding="utf-8")

        foreign_dir = sb.root / "foreign_skill"
        foreign_dir.mkdir()
        codex_dir = sb.home / ".codex" / "skills"
        codex_dir.mkdir(parents=True)
        codex_link = codex_dir / "omastudio"
        codex_link.symlink_to(foreign_dir)

        pi_dir = sb.home / ".pi" / "agent" / "skills"
        pi_dir.mkdir(parents=True)

        proc = sb.run(["skill"])
        assert proc.returncode == 0, f"omastudio skill failed: {proc.stderr}"

        canonical = sb.home / ".agents" / "skills" / "omastudio" / "SKILL.md"
        assert canonical.is_file(), "Canonical ~/.agents/skills/omastudio/SKILL.md not created"
        assert claude_skill.read_text(encoding="utf-8") == "USER_CUSTOM_SKILL\n", (
            "User-owned ~/.claude/skills/omastudio/SKILL.md was overwritten!"
        )
        assert codex_link.is_symlink() and codex_link.resolve() == foreign_dir.resolve(), (
            "Foreign symlink ~/.codex/skills/omastudio was overwritten!"
        )
        assert (pi_dir / "omastudio").is_symlink() and (
            (pi_dir / "omastudio").resolve() == canonical.parent.resolve()
        ), "Empty ~/.pi/agent/skills did not receive managed symlink"


@e2e_test(
    tier=2,
    area="C",
    features=("F9", "F10"),
    desc="Real Papercraft SVG template & MainWindow.qml notifyDesktop enforce negative security contracts (plus validator guards)",
)
def t2_c09_papercraft_unknown_token_and_notification_negative_rules() -> None:
    # Part 1: Real assets/icons/papercraft/omastudio.svg.tpl security & negative-palette audit
    tpl = REPO_ROOT / "assets" / "icons" / "papercraft" / "omastudio.svg.tpl"
    assert tpl.is_file() and not tpl.is_symlink(), (
        f"Real Papercraft SVG template missing or is a symlink: {tpl}"
    )
    raw = tpl.read_text(encoding="utf-8")
    assert not re.search(r"<\s*feGaussianBlur\b", raw, re.IGNORECASE), (
        "Real Papercraft SVG template must not use <feGaussianBlur>"
    )
    assert not re.search(r"<\s*script\b", raw, re.IGNORECASE), (
        "Real Papercraft SVG template must not contain <script> tags"
    )
    assert not re.search(
        r"""(?:xlink:)?href\s*=\s*["']\s*(?:https?:|javascript:|file:)""", raw, re.IGNORECASE
    ), "Real Papercraft SVG template must not contain external or javascript: href URIs"
    assert not re.search(r"\bon[a-z]+\s*=", raw, re.IGNORECASE), (
        "Real Papercraft SVG template must not contain inline on*= event handlers"
    )

    dark_svg = render_papercraft_svg(tpl, PAPERCRAFT_PALETTES["tokyo_night_dark"])
    light_svg = render_papercraft_svg(tpl, PAPERCRAFT_PALETTES["catppuccin_latte_light"])
    assert canonical_svg_xml(dark_svg) != canonical_svg_xml(light_svg), (
        "Real Papercraft SVG canonical XML did not vary between dark and light palettes"
    )

    # Invalid-hex palette rejection on REAL template
    bad_hex_palette = {**PAPERCRAFT_PALETTES["tokyo_night_dark"], "icon_main": "not-a-hex"}
    raised_hex = False
    try:
        render_papercraft_svg(tpl, bad_hex_palette)
    except AssertionError:
        raised_hex = True
    assert raised_hex, "render_papercraft_svg must reject invalid hex color on real template"

    # Missing-token palette rejection on REAL template
    missing_tok_palette = {
        k: v for k, v in PAPERCRAFT_PALETTES["tokyo_night_dark"].items() if k != "icon_main"
    }
    raised_missing = False
    try:
        render_papercraft_svg(tpl, missing_tok_palette)
    except AssertionError:
        raised_missing = True
    assert raised_missing, "render_papercraft_svg must reject missing token on real template"

    # Derived template mutation checks from real template text
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        base_td = Path(td)
        mut_cases = [
            ("blur_injected", raw.replace("</svg>", '<filter><feGaussianBlur stdDeviation="4"/></filter></svg>')),
            ("unknown_token", raw.replace("</svg>", '<rect fill="{{ icon_bogus_unknown }}"/></svg>')),
            ("nan_mix", raw.replace("</svg>", '<rect fill="{{ mix icon_main icon_paper nan% }}"/></svg>')),
            ("abc_mix", raw.replace("</svg>", '<rect fill="{{ mix icon_main icon_paper abc% }}"/></svg>')),
            (
                "comment_only_token",
                '<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 512 512">'
                "<title>Fake</title><!-- {{ icon_main }} --><rect fill=\"#ff0000\"/></svg>",
            ),
        ]
        for label, content in mut_cases:
            mut_tpl = base_td / f"{label}.svg.tpl"
            mut_tpl.write_text(content, encoding="utf-8")
            raised = False
            try:
                render_papercraft_svg(mut_tpl, PAPERCRAFT_PALETTES["tokyo_night_dark"])
            except AssertionError:
                raised = True
            assert raised, f"render_papercraft_svg failed to reject mutated template case {label!r}"

    # Part 2: Real app/qml/MainWindow.qml::notifyDesktop() negative security audit
    mw_raw = (REPO_ROOT / "app" / "qml" / "MainWindow.qml").read_text(encoding="utf-8")
    body = extract_js_function(mw_raw, "notifyDesktop")
    assert "--exec" not in body, "MainWindow.qml notifyDesktop() must never use --exec with --action"
    assert "--with" not in body, "MainWindow.qml notifyDesktop() must never use --with across distinct paths"
    action_flags = re.findall(r"""["']--action["']""", body)
    assert 1 <= len(action_flags) <= 3, (
        f"MainWindow.qml notifyDesktop() must emit 1..3 --action clauses, found {len(action_flags)}"
    )
    assert not re.search(r"""["']xdg-open\s+""", body), (
        "MainWindow.qml notifyDesktop() must not pass space-concatenated 'xdg-open <path>' string"
    )
    assert re.search(r"""\.startsWith\(\s*["']/["']\s*\)""", body), (
        "MainWindow.qml notifyDesktop() must enforce absolute paths (.startsWith('/')) before --action"
    )
    m_cmd = re.search(r"""\[[^\]]*["']omarchy-notification-send["'][^\]]*\]""", body)
    assert m_cmd, "MainWindow.qml notifyDesktop() missing omarchy-notification-send command array"
    assert not re.search(r"""["']--["']""", m_cmd.group(0)), (
        "omarchy-notification-send has no '--' delimiter; must not pass '--' in cmd array"
    )

    # Part 3: Secondary validator negative checks
    bad_argvs = [
        # Combining --exec and --action
        ["Title", "Body", "--exec", "xdg-open", "/a", "--action", "Open", "xdg-open", "/a"],
        # More than 3 --action clauses
        [
            "Title",
            "--action", "A1", "xdg-open", "/1",
            "--action", "A2", "xdg-open", "/2",
            "--action", "A3", "xdg-open", "/3",
            "--action", "A4", "xdg-open", "/4",
        ],
        # --with without --action
        ["Title", "--with", "/tmp/a.jpg"],
        # Single quoted command string containing whitespace
        ["Title", "--action", "Open", "xdg-open /tmp/a.jpg"],
        # Bare --action token instead of absolute path terminates words & starts invalid empty action
        ["Title", "--action", "Open", "xdg-open", "--action"],
        # Upstream omarchy-notification-send rejects '--'
        ["--", "Title", "Body"],
        # Non-numeric -t / -r values
        ["-t", "abc", "Title"],
        ["-r", "abc", "Title"],
        # Whitespace-only action label
        ["Title", "--action", "   ", "xdg-open", "/tmp/a"],
    ]
    for argv in bad_argvs:
        ok, _ = validate_notification_argv(argv)
        assert not ok, f"Invalid notification argv unexpectedly passed validation: {argv!r}"

    # Positive control: absolute path whose basename happens to be `--action` is safe!
    ok_abs, reason = validate_notification_argv(
        ["Title", "Body", "--action", "Open photo", "xdg-open", "/tmp/--action"]
    )
    assert ok_abs, f"Valid absolute path failed notification validator: {reason}"


@e2e_test(
    tier=2,
    area="C",
    features=("F14",),
    desc="shellcheck -x passes cleanly on all repository shell scripts",
)
def t2_c10_shellcheck_all_repo_shell_scripts() -> None:
    scripts = [
        "omastudio",
        "omastudio-status",
        "omastudio-dashboard",
        "tools/fuji-usb/capture.sh",
        "tools/i18n/update.sh",
    ]
    proc = subprocess.run(
        ["shellcheck", "-x", *scripts],
        cwd=str(REPO_ROOT),
        text=True,
        capture_output=True,
        timeout=30,
        check=False,
    )
    assert proc.returncode == 0, f"shellcheck failed:\n{proc.stdout}\n{proc.stderr}"


@e2e_test(
    tier=2,
    area="C",
    features=("F7", "F11"),
    desc="Relative XDG_* env vars are ignored in engine CLI (npu, ai providers) and rejected in host:: / paths:: unit suites",
)
def t2_c11_relative_xdg_env_rejected_in_engine_and_host() -> None:
    with tempfile.TemporaryDirectory(prefix="omastudio_e2e_") as td:
        root = Path(td)
        home = root / "home"
        cwd_dir = root / "cwd"
        spy_bin = root / "spy_bin"
        install_curl_spy(spy_bin, root / "curl.jsonl")

        # 1. Opaque-box CLI: relative XDG_DATA_HOME="relative/data" in `npu` -> falls back to $HOME/.local/share/omastudio/models
        rel_models = cwd_dir / "relative" / "data" / "omastudio" / "models"
        rel_models.mkdir(parents=True)
        (rel_models / "decoy.onnx").write_bytes(b"DECOY")
        home_models = home / ".local" / "share" / "omastudio" / "models"
        home_models.mkdir(parents=True)
        (home_models / "home_real.onnx").write_bytes(b"REAL")
        abs_data = root / "abs_data"
        (abs_data / "omastudio" / "models").mkdir(parents=True)
        (abs_data / "omastudio" / "models" / "abs_real.onnx").write_bytes(b"ABS")

        env_rel_data = base_isolated_env(home, extra={"XDG_DATA_HOME": "relative/data"})
        npu_rel, _ = run_engine_json(["npu"], env=env_rel_data, cwd=cwd_dir)
        assert npu_rel["success"] is True, f"npu failed with relative XDG_DATA_HOME: {npu_rel}"
        assert npu_rel["data"].get("models_dir") == str(home_models), (
            f"Relative XDG_DATA_HOME was not ignored: got {npu_rel['data'].get('models_dir')!r}, expected {str(home_models)!r}"
        )
        assert "home_real.onnx" in (npu_rel["data"].get("models") or []), (
            f"Home model missing: {npu_rel['data']}"
        )
        assert "decoy.onnx" not in (npu_rel["data"].get("models") or []), (
            f"Relative XDG_DATA_HOME decoy leaked: {npu_rel['data']}"
        )

        # Positive control: absolute XDG_DATA_HOME IS honored
        env_abs_data = base_isolated_env(home, xdg_data=abs_data)
        npu_abs, _ = run_engine_json(["npu"], env=env_abs_data, cwd=cwd_dir)
        assert npu_abs["data"].get("models_dir") == str(abs_data / "omastudio" / "models"), (
            f"Absolute XDG_DATA_HOME not honored: {npu_abs['data']}"
        )
        assert "abs_real.onnx" in (npu_abs["data"].get("models") or []), (
            f"Absolute XDG_DATA_HOME model missing: {npu_abs['data']}"
        )

        # 2. Opaque-box CLI: relative XDG_CONFIG_HOME="relative/config" in `ai providers` -> falls back to $HOME/.config
        rel_cfg = cwd_dir / "relative" / "config" / "omastudio"
        rel_cfg.mkdir(parents=True)
        (rel_cfg / "ai-provider.json").write_text(
            json.dumps({"provider": "openai", "model": "from-relative"}), encoding="utf-8"
        )
        home_cfg = home / ".config" / "omastudio"
        home_cfg.mkdir(parents=True)
        (home_cfg / "ai-provider.json").write_text(
            json.dumps({"provider": "anthropic", "model": "from-home"}), encoding="utf-8"
        )
        abs_cfg = root / "abs_cfg"
        (abs_cfg / "omastudio").mkdir(parents=True)
        (abs_cfg / "omastudio" / "ai-provider.json").write_text(
            json.dumps({"provider": "openai", "model": "from-abs"}), encoding="utf-8"
        )

        env_rel_cfg = base_isolated_env(
            home,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin", "XDG_CONFIG_HOME": "relative/config"},
        )
        prov_rcfg, _ = run_engine_json(["ai", "providers"], env=env_rel_cfg, cwd=cwd_dir)
        assert prov_rcfg["success"] is True, f"ai providers failed with relative XDG_CONFIG_HOME: {prov_rcfg}"
        assert prov_rcfg["data"]["choice"].get("model") == "from-home", (
            f"Relative XDG_CONFIG_HOME was not ignored: choice={prov_rcfg['data']['choice']!r}"
        )
        prov_acfg, _ = run_engine_json(
            ["ai", "providers"],
            env=base_isolated_env(home, xdg_config=abs_cfg, extra={"PATH": f"{spy_bin}:/usr/bin:/bin"}),
            cwd=cwd_dir,
        )
        assert prov_acfg["data"]["choice"].get("model") == "from-abs", (
            f"Absolute XDG_CONFIG_HOME not honored: choice={prov_acfg['data']['choice']!r}"
        )

        # 3. Targeted Cargo probes: app/src/host.rs (resolve_xdg_dir relative + `..` traversal) & src/paths.rs
        run_cargo_test_filter("host::", min_passed=6)
        run_cargo_test_filter("paths::", min_passed=1)

        # 4. Opaque-box CLI: relative XDG_STATE_HOME="relative/state" in `ai providers` -> omarchy-local falls back to $HOME/.local/state
        write_status_json(
            cwd_dir / "relative" / "state",
            {"decoy-relative-state": local_model_entry("decoy-relative-state", "http://127.0.0.1:11435/v1")},
            last="decoy-relative-state",
        )
        write_status_json(
            home / ".local" / "state",
            {"real-home-state": local_model_entry("real-home-state", "http://127.0.0.1:11435/v1")},
            last="real-home-state",
        )
        env_rel_state = base_isolated_env(
            home,
            extra={"PATH": f"{spy_bin}:/usr/bin:/bin", "XDG_STATE_HOME": "relative/state"},
        )
        prov_rstate, _ = run_engine_json(["ai", "providers"], env=env_rel_state, cwd=cwd_dir)
        assert prov_rstate["success"] is True, f"ai providers failed with relative XDG_STATE_HOME: {prov_rstate}"
        by_id = {p["id"]: p for p in prov_rstate["data"]["providers"]}
        assert "omarchy-local" in by_id, f"omarchy-local provider not implemented: {sorted(by_id)}"
        ol = by_id["omarchy-local"]
        assert ol["ready"] is True, f"Expected omarchy-local fallback to $HOME/.local/state: {ol}"
        assert "real-home-state" in ol["models"], f"Home state model missing: {ol}"
        assert "decoy-relative-state" not in ol["models"], (
            f"Relative XDG_STATE_HOME='relative/state' was NOT ignored: {ol}"
        )


# ===========================================================================
# AREA D — 50-Language & Region Formats Boundary Cases (8 tests)
# ===========================================================================


@e2e_test(
    tier=2,
    area="D",
    features=("F16",),
    desc="app/build.rs aborts build on lrelease error, all 50 app/i18n/qml_*.ts parse cleanly with matching <TS language>, and lrelease rejects a truncated copy",
)
def t2_d01_lrelease_rejects_malformed_ts_xml() -> None:
    # 1. Verify app/build.rs checks lrelease exit status so malformed .ts aborts build
    build_rs = strip_rust_comments((REPO_ROOT / "app" / "build.rs").read_text(encoding="utf-8"))
    m_cmd = re.search(
        r"Command::new\(\s*&?lrelease\s*\)(.*?)\.(?:status|output)\(\)",
        build_rs,
        re.DOTALL,
    )
    assert m_cmd, "app/build.rs missing Command::new(&lrelease) invocation"
    after_cmd = build_rs[m_cmd.end() : m_cmd.end() + 400]
    assert re.search(r"assert!\s*\(\s*status\.success\(\)", after_cmd) or re.search(
        r"!\s*status\.success\(\)", after_cmd
    ), "app/build.rs must check lrelease status.success() to abort build on malformed .ts"

    # 2. Verify all 50 expected repo .ts files exist, are not symlinks, and parse cleanly with matching <TS language>
    ts_dir = REPO_ROOT / "app" / "i18n"
    ts_files = sorted(ts_dir.glob("qml_*.ts"))
    found_codes = {p.stem.removeprefix("qml_") for p in ts_files}
    missing = sorted(QT_50_LOCALES - found_codes)
    extra = sorted(found_codes - QT_50_LOCALES)
    assert not missing and not extra, (
        f"app/i18n/ must contain all 50 expected Qt .ts catalogs — missing={missing}, extra={extra}"
    )
    for ts_path in ts_files:
        assert not ts_path.is_symlink(), f"Symlink not allowed in app/i18n: {ts_path.name}"
        code = ts_path.stem.removeprefix("qml_")
        try:
            root = ET.parse(ts_path).getroot()
        except ET.ParseError as exc:
            raise AssertionError(f"Malformed XML in {ts_path.name}: {exc}") from exc
        assert root.tag == "TS", f"{ts_path.name}: expected root <TS>, got <{root.tag}>"
        lang = root.attrib.get("language", "")
        if code == "pt":
            ok_lang = lang in {"pt", "pt_PT"}
        elif "_" in code:
            ok_lang = lang == code
        else:
            ok_lang = lang == code or lang.startswith(f"{code}_")
        assert ok_lang, f"{ts_path.name}: <TS language={lang!r}> does not match locale {code!r}"

    # 3. Negative check: lrelease rejects a truncated malformed copy of a real repo .ts catalog
    lr = find_lrelease()
    sample_text = (ts_dir / "qml_ur.ts").read_text(encoding="utf-8")
    with tempfile.TemporaryDirectory(prefix="omastudio_qm_") as td:
        bad_ts = Path(td) / "qml_ur_truncated.ts"
        qm_out = Path(td) / "qml_ur_truncated.qm"
        bad_ts.write_text(sample_text[:400], encoding="utf-8")
        proc = subprocess.run(
            [str(lr), "-silent", "-nounfinished", "-removeidentical", str(bad_ts), "-qm", str(qm_out)],
            text=True,
            capture_output=True,
            check=False,
        )
        assert proc.returncode != 0, "lrelease unexpectedly exited 0 on truncated repo .ts copy"


@e2e_test(
    tier=2,
    area="D",
    features=("F16",),
    desc="app/build.rs passes -nounfinished & -removeidentical to lrelease, all 50 repo qml_*.ts have zero unfinished/vanished/obsolete entries, and lrelease drops unfinished strings",
)
def t2_d02_lrelease_drops_unfinished_entries() -> None:
    # 1. Verify app/build.rs passes -nounfinished and -removeidentical to lrelease
    build_rs = strip_rust_comments((REPO_ROOT / "app" / "build.rs").read_text(encoding="utf-8"))
    m_cmd = re.search(
        r"Command::new\(\s*&?lrelease\s*\)(.*?)\.(?:status|output)\(\)",
        build_rs,
        re.DOTALL,
    )
    assert m_cmd, "app/build.rs missing Command::new(&lrelease) invocation"
    lrel_args = m_cmd.group(1)
    assert '"-nounfinished"' in lrel_args, "app/build.rs must pass -nounfinished to lrelease"
    assert '"-removeidentical"' in lrel_args, "app/build.rs must pass -removeidentical to lrelease"

    # 2. Verify all 50 repo app/i18n/qml_*.ts contain zero unfinished, vanished, or obsolete translations
    ts_dir = REPO_ROOT / "app" / "i18n"
    ts_files = sorted(ts_dir.glob("qml_*.ts"))
    found_codes = {p.stem.removeprefix("qml_") for p in ts_files}
    missing = sorted(QT_50_LOCALES - found_codes)
    extra = sorted(found_codes - QT_50_LOCALES)
    assert not missing and not extra, (
        f"app/i18n/ must contain all 50 expected Qt .ts catalogs — missing={missing}, extra={extra}"
    )
    bad_entries: list[str] = []
    for ts_path in ts_files:
        try:
            root = ET.parse(ts_path).getroot()
        except ET.ParseError as exc:
            raise AssertionError(f"Malformed XML in {ts_path.name}: {exc}") from exc
        for msg in root.iter("message"):
            tr = msg.find("translation")
            tr_type = tr.get("type") if tr is not None else "missing"
            if tr_type in ("missing", "unfinished", "vanished", "obsolete"):
                bad_entries.append(f"{ts_path.name}:{tr_type}:{msg.findtext('source')!r}")
    assert not bad_entries, (
        f"Found unfinished/vanished/obsolete translations in repo .ts catalogs: {bad_entries[:10]}"
    )

    # 3. Behavioral check: lrelease -nounfinished -removeidentical strips unfinished canary from .qm
    lr = find_lrelease()
    with tempfile.TemporaryDirectory(prefix="omastudio_qm_") as td:
        ts = Path(td) / "qml_tr.ts"
        qm = Path(td) / "qml_tr.qm"
        ts.write_text(
            '<?xml version="1.0" encoding="utf-8"?>\n'
            '<TS version="2.1" language="tr_TR">\n'
            "<context><name>Demo</name>\n"
            "<message><source>Hello</source><translation>FINISHED_CANARY_XYZ</translation></message>\n"
            '<message><source>Draft</source><translation type="unfinished">UNFINISHED_CANARY_ABC</translation></message>\n'
            "</context></TS>\n",
            encoding="utf-8",
        )
        proc = subprocess.run(
            [str(lr), "-silent", "-nounfinished", "-removeidentical", str(ts), "-qm", str(qm)],
            text=True,
            capture_output=True,
            check=False,
        )
        assert proc.returncode == 0, f"lrelease failed: {proc.stderr}"
        raw = qm.read_bytes()
        assert "FINISHED_CANARY_XYZ".encode("utf-16-be") in raw, "Finished string missing from .qm"
        assert "UNFINISHED_CANARY_ABC".encode("utf-16-be") not in raw, (
            "Unfinished string was NOT stripped by -nounfinished!"
        )


@e2e_test(
    tier=2,
    area="D",
    features=("F15",),
    desc="language.rs disambiguates pt vs pt_BR, no->nb, es-MX->es, tl->fil, sr, zh_HK/zh_SG, and rejects invalid/traversal inputs",
)
def t2_d03_language_disambiguation_edge_cases() -> None:
    lang_rs = (REPO_ROOT / "app" / "src" / "language.rs").read_text(encoding="utf-8")
    assert '"fil"' in lang_rs and '"tl"' in lang_rs, "app/src/language.rs must map tl -> fil"
    assert '"pt"' in lang_rs and '"pt_BR"' in lang_rs, (
        "app/src/language.rs must distinguish 'pt' from 'pt_BR'"
    )
    assert '"nb"' in lang_rs and '"no"' in lang_rs, (
        "app/src/language.rs must map 'no' -> 'nb'"
    )
    assert '"sr"' in lang_rs or "sr_RS" in lang_rs, (
        "app/src/language.rs must support Serbian ('sr')"
    )
    # Old baseline assertion `best_match("pt_PT") == Some("pt_BR")` must be updated once pt exists
    assert 'assert_eq!(best_match("pt_PT").as_deref(), Some("pt_BR"))' not in lang_rs, (
        "app/src/language.rs still maps pt_PT to pt_BR instead of pt!"
    )
    assert 'assert_eq!(omarchy_code("sw"), None)' not in lang_rs, (
        "app/src/language.rs still asserts Swahili (sw) is unsupported!"
    )
    run_cargo_test_filter("language::", min_passed=5)


@e2e_test(
    tier=2,
    area="D",
    features=("F15",),
    desc="language.rs region parser handles quoted/unquoted 51-omarchy-region, LC_NUMERIC fallback, missing file, and rejects malformed/injection inputs",
)
def t2_d04_region_file_edge_cases_and_malformed_inputs() -> None:
    lang_rs = (REPO_ROOT / "app" / "src" / "language.rs").read_text(encoding="utf-8")
    assert "51-omarchy-region" in lang_rs, "app/src/language.rs missing 51-omarchy-region parser"
    assert "LC_TIME" in lang_rs and "LC_NUMERIC" in lang_rs, (
        "Region parser must read LC_TIME with LC_NUMERIC fallback"
    )
    assert "O_NOFOLLOW" in lang_rs or "custom_flags" in lang_rs or "symlink_metadata" in lang_rs or "take(" in lang_rs, (
        "Region file reader should enforce bounded / safe file reading"
    )
    run_cargo_test_filter("language::", min_passed=5)


@e2e_test(
    tier=2,
    area="D",
    features=("F16",),
    desc="Serbian qml_sr.ts and omarchy-plugin/i18n/sr.json are genuinely Cyrillic (catching accidental Latin regression)",
)
def t2_d05_serbian_strictly_cyrillic_no_latin_regression() -> None:
    ts_sr = REPO_ROOT / "app" / "i18n" / "qml_sr.ts"
    assert ts_sr.is_file(), "app/i18n/qml_sr.ts missing"
    root = ET.parse(ts_sr).getroot()
    total_with_letters = 0
    cyrillic_count = 0
    for msg in root.iter("message"):
        tr = msg.find("translation")
        if tr is None or tr.get("type") in ("vanished", "obsolete"):
            continue
        forms = [f.text or "" for f in tr.iter("numerusform")] if msg.get("numerus") == "yes" else [tr.text or ""]
        for txt in forms:
            if re.search(r"[^\W\d_]{2,}", txt, re.UNICODE):
                total_with_letters += 1
                if re.search(r"[\u0400-\u04FF]", txt):
                    cyrillic_count += 1
    assert total_with_letters > 500, f"qml_sr.ts has too few translated strings ({total_with_letters})"
    ratio = cyrillic_count / total_with_letters
    assert ratio >= 0.85, (
        f"qml_sr.ts Cyrillic ratio too low ({cyrillic_count}/{total_with_letters} = {ratio:.1%}); "
        f"possible Serbian Latin regression!"
    )

    plugin_sr = REPO_ROOT / "omarchy-plugin" / "i18n" / "sr.json"
    assert plugin_sr.is_file(), "omarchy-plugin/i18n/sr.json missing"
    data = json.loads(plugin_sr.read_text(encoding="utf-8"))
    assert any(isinstance(v, str) and re.search(r"[\u0400-\u04FF]", v) for v in data.values()), (
        f"omarchy-plugin/i18n/sr.json lacks Cyrillic characters: {data}"
    )


@e2e_test(
    tier=2,
    area="D",
    features=("F16",),
    desc="Zero Turkish-only characters [ğıİşĞŞ] leaked into any non-Turkish .ts catalog",
)
def t2_d06_zero_turkish_leakage_across_non_tr_ts() -> None:
    ts_files = sorted((REPO_ROOT / "app" / "i18n").glob("qml_*.ts"))
    assert len(ts_files) == 50, f"Expected 50 qml_*.ts files, found {len(ts_files)}"
    tr_only = re.compile(r"[ğıİşĞŞ]")
    leaks: list[str] = []
    for ts in ts_files:
        code = ts.stem.removeprefix("qml_")
        if code == "tr":
            continue
        root = ET.parse(ts).getroot()
        for msg in root.iter("message"):
            src = msg.findtext("source") or ""
            if tr_only.search(src):
                continue
            tr = msg.find("translation")
            if tr is None or tr.get("type") in ("vanished", "obsolete"):
                continue
            forms = [f.text or "" for f in tr.iter("numerusform")] if msg.get("numerus") == "yes" else [tr.text or ""]
            for txt in forms:
                if tr_only.search(txt):
                    leaks.append(f"{ts.name}: {txt!r}")
    assert not leaks, f"Turkish-only characters leaked into non-tr catalogs: {leaks[:10]}"


@e2e_test(
    tier=2,
    area="D",
    features=("F8", "F16"),
    desc="omarchy-plugin/i18n has zero symlinks, zero Qt-underscore/wrong filenames, valid flat JSON, and identical key set to en.json",
)
def t2_d07_plugin_i18n_no_symlinks_no_qt_underscore_names_and_key_parity() -> None:
    i18n_dir = REPO_ROOT / "omarchy-plugin" / "i18n"
    assert i18n_dir.is_dir(), "omarchy-plugin/i18n/ missing"

    for bad_name in ("pt_BR.json", "zh_CN.json", "zh_TW.json", "nb.json", "es.json"):
        assert not (i18n_dir / bad_name).exists(), (
            f"Wrong Qt-code filename {bad_name} in omarchy-plugin/i18n/ (must use Omarchy codes: pt-BR, zh-CN, zh-TW, no, es-MX)"
        )

    files = sorted(i18n_dir.glob("*.json"))
    assert {f.stem for f in files} == OMARCHY_50_LOCALES, (
        f"Expected exact 50 Omarchy locale JSONs, found {len(files)}"
    )

    en_data = json.loads((i18n_dir / "en.json").read_text(encoding="utf-8"))
    en_keys = set(en_data.keys())
    assert en_keys, "omarchy-plugin/i18n/en.json is empty"

    for path in files:
        assert not path.is_symlink(), f"Symlink forbidden in omarchy-plugin/i18n: {path}"
        raw_bytes = path.read_bytes()
        assert not raw_bytes.startswith(b"\xef\xbb\xbf"), f"UTF-8 BOM not allowed in {path.name}"
        data = json.loads(raw_bytes.decode("utf-8"))
        assert isinstance(data, dict), f"omarchy-plugin/i18n/{path.name} root must be a JSON object"
        assert set(data.keys()) == en_keys, (
            f"{path.name} key set {sorted(data.keys())} != en.json {sorted(en_keys)}"
        )


@e2e_test(
    tier=2,
    area="D",
    features=("F16",),
    desc="All 6 new non-Latin catalogs (bg, bn, si, sr, ta, ur) contain genuine native-script translations (>80%)",
)
def t2_d08_non_latin_all_6_new_scripts_have_genuine_glyphs() -> None:
    for code, pattern in sorted(NEW_6_NON_LATIN_SCRIPTS.items()):
        ts_path = REPO_ROOT / "app" / "i18n" / f"qml_{code}.ts"
        assert ts_path.is_file(), f"Missing new non-Latin catalog {ts_path.name}"
        rx = re.compile(pattern)
        root = ET.parse(ts_path).getroot()
        total = 0
        matched = 0
        for msg in root.iter("message"):
            tr = msg.find("translation")
            if tr is None or tr.get("type") in ("vanished", "obsolete"):
                continue
            forms = [f.text or "" for f in tr.iter("numerusform")] if msg.get("numerus") == "yes" else [tr.text or ""]
            for txt in forms:
                if re.search(r"[^\W\d_]{2,}", txt, re.UNICODE):
                    total += 1
                    if rx.search(txt):
                        matched += 1
        assert total > 500, f"{ts_path.name} has too few translated entries ({total})"
        ratio = matched / total
        assert ratio >= 0.80, (
            f"{ts_path.name} native-script coverage too low ({matched}/{total} = {ratio:.1%})"
        )


# ===========================================================================
# AREA E — Packaging, Supply-Chain Hygiene & Docs Negative Guards (6 tests)
# ===========================================================================


@e2e_test(
    tier=2,
    area="E",
    features=("F17",),
    desc="check-version.py rejects mismatched tag v9.9.9 (exit != 0) and accepts refs/tags/v<version>",
)
def t2_e01_check_version_rejects_mismatched_tag_and_accepts_ref() -> None:
    ver = tomllib.loads((REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]

    bad = subprocess.run(
        ["python3", str(REPO_ROOT / "tools" / "release" / "check-version.py"), "v9.9.9"],
        cwd=str(REPO_ROOT),
        text=True,
        capture_output=True,
        check=False,
    )
    assert bad.returncode != 0, "check-version.py unexpectedly accepted mismatched tag v9.9.9!"

    good = subprocess.run(
        ["python3", str(REPO_ROOT / "tools" / "release" / "check-version.py"), f"refs/tags/v{ver}"],
        cwd=str(REPO_ROOT),
        text=True,
        capture_output=True,
        check=False,
    )
    assert good.returncode == 0, f"check-version.py rejected refs/tags/v{ver}: {good.stdout} {good.stderr}"


@e2e_test(
    tier=2,
    area="E",
    features=("F17",),
    desc="Every non-binary source asset/glob referenced by PKGBUILD package() and release.yml exists in repository",
)
def t2_e02_no_dangling_asset_paths_in_pkgbuild_and_release_yml() -> None:
    pkg_body = extract_pkgbuild_function((REPO_ROOT / "PKGBUILD").read_text(encoding="utf-8"), "package")
    rel_text = (REPO_ROOT / ".github" / "workflows" / "release.yml").read_text(encoding="utf-8")

    # Verify all required static repo assets exist and are matched
    expected_globs = [
        "omastudio",
        "omastudio-dashboard",
        "omastudio-status",
        "assets/icc/*.icc",
        "omastudio.desktop",
        "assets/icon.svg",
        "assets/icon-mono.svg",
        "assets/icons/papercraft/omastudio.svg.tpl",
        "omarchy-plugin/Panel.qml",
        "omarchy-plugin/manifest.json",
        "omarchy-plugin/i18n/*.json",
        "skill/omastudio/SKILL.md",
        "packaging/udev/70-omastudio-cameras.rules",
        "LICENSE",
        "README.md",
        "README.tr.md",
        "CHANGELOG.md",
    ]
    for pattern in expected_globs:
        matches = glob.glob(str(REPO_ROOT / pattern))
        assert matches, f"Required packaged asset does not exist in repo: {pattern}"

    # Extract ONLY repo-relative source tokens from install/cp commands (skipping flags & $pkgdir/dist/ destinations)
    for label, block in (("PKGBUILD", pkg_body), ("release.yml", rel_text)):
        sources = extract_install_cp_sources(block)
        assert sources, f"No source asset paths parsed from {label} install/cp commands"
        for tok in sources:
            matches = glob.glob(str(REPO_ROOT / tok))
            assert matches, f"Dangling source asset path in {label}: {tok!r}"


@e2e_test(
    tier=2,
    area="E",
    features=("F17",),
    desc="Workflow YAMLs have zero tabs, 40-char SHA-pinned actions, permissions: {}, persist-credentials: false, and job timeouts",
)
def t2_e03_workflow_yaml_supply_chain_and_hygiene() -> None:
    sha_pin_re = re.compile(r"^[^@\s]+@[0-9a-f]{40}$")
    for wf_name in ("ci.yml", "release.yml", "pacman-repo.yml"):
        text = (REPO_ROOT / ".github" / "workflows" / wf_name).read_text(encoding="utf-8")
        assert "\t" not in text, f"{wf_name} contains tab character(s)"
        assert re.search(r"^permissions:\s*\{\s*\}\s*$", text, re.MULTILINE), (
            f"{wf_name} missing top-level `permissions: {{}}`"
        )

        uses = extract_workflow_uses(text)
        assert uses, f"{wf_name} has no uses: actions"
        for ref in uses:
            if ref.startswith("./.github/workflows/"):
                assert (REPO_ROOT / ref.removeprefix("./")).is_file(), (
                    f"{wf_name} references missing local workflow: {ref!r}"
                )
            else:
                assert sha_pin_re.match(ref), f"{wf_name} action not pinned to 40-hex commit SHA: {ref!r}"

        # Every actions/checkout must disable persist-credentials
        checkout_count = sum(1 for u in uses if u.startswith("actions/checkout@"))
        persist_false_count = len(re.findall(r"persist-credentials:\s*false\b", text))
        assert persist_false_count >= checkout_count, (
            f"{wf_name}: {checkout_count} actions/checkout steps but only {persist_false_count} persist-credentials: false"
        )

        jobs = parse_workflow_jobs(text)
        assert jobs, f"{wf_name} has no jobs"
        for jid, jbody in jobs.items():
            if re.search(r"^\s+uses:\s*\./\.github/workflows/", jbody, re.MULTILINE):
                continue
            assert re.search(r"^\s+timeout-minutes:\s*\d+", jbody, re.MULTILINE), (
                f"{wf_name} job {jid!r} missing timeout-minutes"
            )


@e2e_test(
    tier=2,
    area="E",
    features=("F18",),
    desc="Docs structurally place every Glassy override rule in hyprland.lua after default.hypr.toggles with override and no_blur",
)
def t2_e04_no_glassy_looknfeel_antipattern_in_docs() -> None:
    for doc_name in ("README.md", "README.tr.md", "skill/omastudio/SKILL.md"):
        doc = (REPO_ROOT / doc_name).read_text(encoding="utf-8")
        assert_glassy_doc_structure(
            doc,
            doc_name,
            require_rule=doc_name in ("README.md", "README.tr.md"),
        )


@e2e_test(
    tier=2,
    area="E",
    features=("F17", "F19"),
    desc="tests/e2e contains ZERO .rs files and Cargo workspace + Cargo.lock remain cleanly lockstepped",
)
def t2_e05_cargo_tests_layout_isolation_and_lockfile_hygiene() -> None:
    rs_files = list((REPO_ROOT / "tests" / "e2e").rglob("*.rs"))
    assert not rs_files, f"tests/e2e/ MUST contain zero .rs files, found: {rs_files}"

    root_toml = tomllib.loads((REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    assert root_toml["workspace"]["members"] == [".", "app"], (
        f"Unexpected workspace members in Cargo.toml: {root_toml['workspace']['members']!r}"
    )
    ver = root_toml["package"]["version"]
    app_ver = tomllib.loads((REPO_ROOT / "app" / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    assert app_ver == ver, f"app/Cargo.toml version {app_ver!r} != root Cargo.toml version {ver!r}"

    lock_text = (REPO_ROOT / "Cargo.lock").read_text(encoding="utf-8")
    for pkg in ("omastudio-engine", "omastudio-app"):
        assert re.search(
            rf'name = "{pkg}"\nversion = "{re.escape(ver)}"', lock_text
        ), f"Cargo.lock missing {pkg} at version {ver}"


@e2e_test(
    tier=2,
    area="E",
    features=("F18",),
    desc="README.md and README.tr.md have zero broken relative markdown links under Option A (50 UI / 30 docs)",
)
def t2_e06_option_a_docs_no_broken_relative_links() -> None:
    link_re = re.compile(r"!?\[[^\]]*\]\(([^)]+)\)")
    for doc_name in ("README.md", "README.tr.md"):
        doc_path = REPO_ROOT / doc_name
        text = strip_markdown_fenced_blocks(doc_path.read_text(encoding="utf-8"))
        broken: list[str] = []
        for raw_target in link_re.findall(text):
            target = raw_target.strip().split()[0]
            if (
                not target
                or target.startswith(("http://", "https://", "mailto:", "#", "file://"))
            ):
                continue
            rel = target.split("#", 1)[0]
            if not rel:
                continue
            resolved = (doc_path.parent / rel).resolve()
            if not resolved.exists():
                broken.append(f"{doc_name} -> {target}")
        assert not broken, f"Broken relative markdown links found: {broken}"
